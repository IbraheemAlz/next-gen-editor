//! Issues #301 / #298 — recording tracked deletions and STRUCTURAL tracked
//! changes: a paragraph break typed with review mode on (an inserted
//! paragraph mark) and a deletion of any range inside one container —
//! paragraph marks included (deleted marks). Issue #366 — a paste (plain
//! multi-line or rich) with review mode on records its text and every
//! paragraph mark it creates as inserted. Issue #618 — a deletion over a
//! CELL RECTANGLE marks the contents of its cells and nothing else. Issue
//! #804 — an inserted picture, and like it (issue #830) a note's reference, a
//! text box and a field. The other text-level recorders
//! (`tracked_insert_text` in `lib.rs`, `tracked_apply_style_targets` in
//! `tracked_format.rs`) live beside it; resolution (accept / reject) lives in
//! `revisions.rs`. Every recorder works on whatever tree it is called on:
//! the body, or (issue #368) a story as a tree of its own.
//!
//! Every text change goes through [`crate::Paragraph::splice_text`] (via
//! `revisions::remove_text`, the #265 own-insertion path that also shifts
//! every other offset table) and its edit record through
//! [`DocumentTree::remap_text_edit_record`]; every paragraph merge
//! through [`DocumentTree::merge_paragraph_with_next`] — so source markup
//! and comment anchors stay in step (issues #250 / #252 / #253).

use std::fmt;

use crate::text_remap::TextEdit;
use crate::{
    Block, BlockPath, DocumentTree, ImageBlob, LogicalPos, Paragraph, PathStep, ReviewStamp,
    Revision, RevisionKind, RowDelete, SourceMarkup, SpanStyle, bump_last_block_index,
    mutate_paragraph_in_top, order_positions,
};

/// Issue #298 — why a tracked deletion could not be recorded. The editor
/// answers it as an `Event::Error` (never a silent no-op). Since issue
/// #365 every range between two paragraphs is recordable — across cells
/// and over tables too — so the only refusal left is a malformed end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackedEditError {
    /// An end of the range does not address a paragraph.
    NoParagraph,
}

impl fmt::Display for TrackedEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoParagraph => "the deletion range does not address a paragraph",
        })
    }
}

impl std::error::Error for TrackedEditError {}

/// Issue #298 — a recorded tracked deletion: the new tree, and where the
/// range's ends landed in it (the reviewer's own pending insertions inside
/// the range were removed outright, so the end can move).
#[derive(Debug, Clone)]
pub struct TrackedDeletion {
    pub doc: DocumentTree,
    pub start: LogicalPos,
    pub end: LogicalPos,
}

/// A paragraph-mark revision (`start` / `end` are unused on a mark).
pub(crate) fn mark_change(kind: RevisionKind, author: &str, date: &str) -> Revision {
    Revision {
        start: 0,
        end: 0,
        kind,
        author: author.to_owned(),
        date: date.to_owned(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }
}

/// Issue #301 — the text revisions of a paragraph split at byte `at`: the
/// left half keeps those before `at`, the right half gets those after it
/// (shifted), and a change straddling `at` is cut in two. The right piece
/// of a cut change carries no source `w:id` (ids are document-unique; the
/// writer assigns one). Issue #292 — the one cut every split uses:
/// [`Paragraph::split_at`] calls it, and `Paragraph::concat` re-joins the
/// two pieces at the seam.
pub(crate) fn split_revisions(revs: &[Revision], at: u32) -> (Vec<Revision>, Vec<Revision>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for r in revs {
        if r.start < at {
            left.push(Revision {
                end: r.end.min(at),
                ..r.clone()
            });
        }
        if r.end > at {
            right.push(Revision {
                start: r.start.max(at) - at,
                end: r.end - at,
                id: if r.start < at { None } else { r.id },
                ..r.clone()
            });
        }
    }
    left.retain(|r| r.start < r.end);
    right.retain(|r| r.start < r.end);
    (left, right)
}

/// Record the `len` bytes just inserted at `off` of `para` as `author`'s
/// insertion — typed text or (issue #804) a picture's sentinel. `para` is
/// the paragraph after the insertion, its overlays already shifted by the
/// one range rule ([`Paragraph::shift_revisions`]); `pre` its revisions
/// before it. The boundary rules are [`DocumentTree::tracked_insert_text`]'s:
/// inside an own insertion nothing is added (it grew), a deletion it landed
/// in parts around it, an own insertion ending at `off` grows over it, and
/// anything else gets a record of its own.
pub(crate) fn record_insertion(
    para: &mut Paragraph,
    pre: &[Revision],
    off: u32,
    len: u32,
    author: &str,
    date: &str,
) {
    let inside_own = pre.iter().any(|r| {
        r.kind == RevisionKind::Insert && r.start < off && off < r.end && r.author == author
    });
    let inside_delete = pre
        .iter()
        .any(|r| r.kind == RevisionKind::Delete && r.start <= off && off < r.end);
    /* The shift grew that deletion over the insertion: cut it back into the
    halves on either side. (One that STARTED at `off` was moved behind the
    insertion whole.) */
    if inside_delete {
        let mut parted = Vec::with_capacity(para.revisions.len() + 1);
        for r in para.revisions.drain(..) {
            if !(r.kind == RevisionKind::Delete && r.start <= off && off + len < r.end) {
                parted.push(r);
                continue;
            }
            let half = |start, end| Revision {
                start,
                end,
                id: None,
                prev_attrs: None,
                move_name: None,
                ..r.clone()
            };
            if off > r.start {
                parted.push(half(r.start, off));
            }
            parted.push(half(off + len, r.end));
        }
        para.revisions = parted;
    }
    if !inside_own {
        let left = para
            .revisions
            .iter_mut()
            .find(|r| r.kind == RevisionKind::Insert && r.end == off && r.author == author);
        match left {
            Some(left) => {
                left.end = off + len;
                left.date = date.to_owned();
            }
            None => para.revisions.push(Revision {
                start: off,
                end: off + len,
                ..mark_change(RevisionKind::Insert, author, date)
            }),
        }
    }
    para.dirty = true;
}

/// Issue #847 — record that `stamp`'s author replaced bytes `[a, b)` of
/// `para` by `text` (Change Case): the old text is marked deleted and the
/// new one inserted behind it ([`insert_behind`]). Nothing in `[a, b)` may be
/// deleted already or the author's own insertion (that is edited, not
/// recorded).
pub(crate) fn record_replacement(
    para: &mut Paragraph,
    (a, b): (u32, u32),
    text: &str,
    parts: &[(u32, SpanStyle)],
    stamp: ReviewStamp<'_>,
) -> TextEdit {
    let edit = insert_behind(para, (a, b), text, parts, stamp);
    mark_deleted(para, a, b, stamp.author, stamp.date);
    edit
}

/// Record `text` as `stamp`'s insertion behind the text `[a, b)` of `para` it
/// replaces, formatted per `parts` (the offset in `text` each part starts at,
/// and its formatting). It belongs to what the replaced text's last character
/// belongs to (its source run, its link, its field, its comment) but to no
/// older tracked change. Returns the edit for the caller's comment-anchor
/// remap.
pub(crate) fn insert_behind(
    para: &mut Paragraph,
    (a, b): (u32, u32),
    text: &str,
    parts: &[(u32, SpanStyle)],
    stamp: ReviewStamp<'_>,
) -> TextEdit {
    /* The insertion is spelled as a replacement of the last character by
    itself plus the new text, so every overlay on it reaches over the new
    text too ([`Paragraph::with_spliced_range`]). */
    let last = para.text[a as usize..b as usize]
        .char_indices()
        .next_back()
        .map_or(a, |(i, _)| a + i as u32);
    let grown = format!("{}{text}", &para.text[last as usize..b as usize]);
    let old_len = para.text.len() as u32;
    let edit = TextEdit {
        at: last,
        removed: b - last,
        inserted: grown.len() as u32,
    };
    *para = para.with_spliced_range(last, b, &grown);
    SourceMarkup::note_replace(&mut para.source_markup, old_len, last, b, edit.inserted);
    let end = b + text.len() as u32;
    for (i, (from, style)) in parts.iter().enumerate() {
        let to = parts.get(i + 1).map_or(end, |(next, _)| b + next);
        *para = para.set_style(b + from, to, style.clone());
    }
    /* No older change covers the new text. */
    let (mut revisions, after) = split_revisions(&para.revisions, end);
    revisions = split_revisions(&revisions, b).0;
    revisions.extend(after.into_iter().map(|r| Revision {
        start: r.start + end,
        end: r.end + end,
        ..r
    }));
    para.revisions = revisions;
    para.revisions.push(Revision {
        start: b,
        end,
        ..mark_change(RevisionKind::Insert, stamp.author, stamp.date)
    });
    para.dirty = true;
    edit
}

impl DocumentTree {
    /// This tree, in which an object or a field of `len` bytes was just put in
    /// at `at` of `before`, with it recorded as `review`'s insertion
    /// ([`record_insertion`]): a picture (issue #804), a note's reference, a
    /// text box, a field's result (issue #830). Rejecting it takes the bytes
    /// and what stands on them (`revisions::remove_text`), accepting keeps
    /// both, and the writer wraps their runs in `<w:ins>`. An `at` in no
    /// paragraph is the last one's, where the untracked insertions put it.
    pub fn insertion_recorded(
        mut self,
        before: &Self,
        at: &LogicalPos,
        len: u32,
        review: ReviewStamp<'_>,
    ) -> Self {
        let last = || self.path_to_last_top_paragraph();
        let path = match self.paragraph_at_path(&at.path) {
            Some(_) => Some(at.path.clone()),
            None => last(),
        };
        let Some((path, was)) = path.and_then(|p| before.paragraph_at_path(&p).map(|w| (p, w)))
        else {
            return self;
        };
        let off = was.snap_offset(at.offset);
        let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
            let (author, date) = (review.author, review.date);
            record_insertion(p, &was.revisions, off, len, author, date);
        });
        self
    }

    /// Issue #804 — [`Self::insert_inline_image_at`] with review mode on
    /// ([`Self::insertion_recorded`]).
    pub fn tracked_insert_inline_image_at(
        &self,
        at: LogicalPos,
        blob: ImageBlob,
        width_emu: i64,
        height_emu: i64,
        author: &str,
        date: &str,
    ) -> Self {
        const SENTINEL_LEN: u32 = '\u{FFFC}'.len_utf8() as u32;
        self.insert_inline_image_at(at.clone(), blob, width_emu, height_emu)
            .insertion_recorded(self, &at, SENTINEL_LEN, ReviewStamp { author, date })
    }

    /// Issue #301 — a paragraph break typed with review mode on: split
    /// the paragraph at `at` (exactly [`Self::split_paragraph`]) and record
    /// the NEW paragraph mark — the one now ending the left half, at the
    /// split point; the original mark stays with the right half (#262's
    /// travel rule) — as inserted by `author`. That is Word's
    /// `<w:pPr><w:rPr><w:ins/>` on the first paragraph: accepting keeps
    /// the break, rejecting merges the two paragraphs back
    /// ([`Self::resolve_all_revisions`], or the single decision on the
    /// left paragraph's mark).
    ///
    /// Issue #677 — Enter at the END of a paragraph whose style names
    /// another `<w:next>` (Heading 1 → Normal) also changes the ORIGINAL
    /// mark's properties: the right half — the paragraph that keeps it —
    /// takes the next style. That is a paragraph-property change like
    /// any other (issue #662's recorder, [`Paragraph::settle_props_change`]):
    /// the right half records what the paragraph had, so rejecting
    /// everything restores the original paragraph exactly (an empty
    /// Heading 1 + Enter + Reject All is one empty Heading 1 again, not a
    /// Normal one), and accepting keeps both paragraphs as typed.
    pub fn tracked_split_paragraph(&self, at: LogicalPos, author: &str, date: &str) -> Self {
        /* The paragraph the new mark ends: the addressed one, or — on a
        document with no paragraph at all, where `split_paragraph`
        appends two empty ones — the first appended. */
        let target = if self.paragraph_at_path(&at.path).is_some() {
            Some(at.path.clone())
        } else if self.paragraph_count() == 0 && self.path_to_first_paragraph_deep().is_none() {
            Some(BlockPath::top(self.blocks.len() as u32))
        } else {
            None
        };
        let original = self.paragraph_at_path(&at.path).cloned();
        /* Issue #1110 — struck text is no text: what Enter makes of the
        paragraph without it. */
        let halves = self.halves_when_accepted(&at);
        let mut out = self.split_paragraph(at);
        if let Some(path) = target {
            /* Issue #677 — the original mark's paragraph (the right half)
            records the next-style switch, if any. */
            let right_path = bump_last_block_index(&path);
            let review = Some(ReviewStamp { author, date });
            let new_line = out
                .paragraph_at_path(&path)
                .is_some_and(|p| p.text.is_empty());
            let right = original.as_ref().and_then(|original| {
                let mut right = out.paragraph_at_path(&right_path)?.clone();
                if let Some((_, like)) = &halves {
                    /* A rejection takes the look of the mark from the text in
                    front of it, or from here: then it is on the record. */
                    let of_text_in_front = right.text.is_empty() && !new_line;
                    let mark = if of_text_in_front { like } else { original };
                    right.mark_style = mark.mark_style.clone();
                }
                let settled = right.settle_props_change(original, review);
                (settled || halves.is_some()).then_some(right)
            });
            /* The new mark looks like the old one, and what is pending about
            that look is pending here too: a rejection finds the first one
            on either of them. */
            let pending = original.iter().flat_map(|p| &p.mark_revisions);
            let restyled = pending
                .filter(|r| r.kind == RevisionKind::FormatChange)
                .map(|r| Revision {
                    id: None,
                    ..r.clone()
                });
            let new_mark = std::iter::once(mark_change(RevisionKind::Insert, author, date));
            let new_mark: Vec<Revision> = new_mark.chain(restyled).collect();
            let mut blocks = out.blocks.clone();
            let _ = mutate_paragraph_in_top(&mut blocks, &path, |p| {
                p.mark_revisions = new_mark;
                if let Some((like, _)) = halves.as_ref().filter(|_| new_line) {
                    p.mark_style = like.mark_style.clone();
                }
                p.dirty = true;
            });
            if let Some(right) = right {
                let _ = mutate_paragraph_in_top(&mut blocks, &right_path, |p| *p = right);
            }
            out.blocks = blocks;
            if let Some(halves) = &halves {
                out = out.with_halves_set_like(&path, halves, ReviewStamp { author, date });
            }
        }
        out
    }

    /// Issue #366 — a multi-line plain paste with review mode on: exactly
    /// [`Self::insert_multiline`], with every line going through the
    /// tracked typing path ([`Self::tracked_insert_text`] — one `Insert`
    /// per line, growing an adjacent insertion of `author`'s, splitting a
    /// deletion it lands in) and every newline through the tracked
    /// paragraph break ([`Self::tracked_split_paragraph`] — the new mark
    /// is inserted). Rejecting the result removes the text and merges the
    /// paragraphs back; accepting keeps both. Returns the new tree and the
    /// caret at the end of the last pasted line.
    pub fn tracked_insert_multiline(
        &self,
        at: LogicalPos,
        text: &str,
        author: &str,
        date: &str,
    ) -> (Self, LogicalPos) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mut doc = self.clone();
        let mut cur = at;
        for (i, line) in lines.iter().enumerate() {
            /* Where the line lands: `tracked_insert_text` snaps the
            offset against the pre-insert text and appends at the
            document end when the path is stale — mirror both. */
            let landed = doc
                .paragraph_at_path(&cur.path)
                .map(|p| p.snap_offset(cur.offset));
            doc = doc.tracked_insert_text(cur.clone(), line, author.to_owned(), date.to_owned());
            let path = if landed.is_some() {
                cur.path.clone()
            } else {
                doc.path_to_last_paragraph_deep()
                    .unwrap_or(BlockPath::top(0))
            };
            let start = landed.unwrap_or_else(|| {
                doc.paragraph_at_path(&path)
                    .map_or(0, |p| p.text.len().saturating_sub(line.len()) as u32)
            });
            let after = LogicalPos::new(path.clone(), start + line.len() as u32);
            if i + 1 < lines.len() {
                doc = doc.tracked_split_paragraph(after, author, date);
                cur = LogicalPos::new(bump_last_block_index(&path), 0);
            } else {
                cur = after;
            }
        }
        (doc, cur)
    }

    /// Issue #366 — a rich (HTML) paste with review mode on: exactly
    /// [`Self::insert_rich_blocks`], with the pasted content recorded as
    /// `author`'s insertion. The fragment is new text whatever it carried:
    /// each pasted paragraph (table cells included) becomes ONE `Insert`
    /// over its text. Every paragraph mark the paste CREATES is an
    /// inserted mark: the one now ending the head (the first pasted
    /// paragraph's, or — when the paste opens with a table — the head's
    /// fresh mark) and each middle paragraph's; the last pasted
    /// paragraph's mark gives way to the target's original one, which
    /// ends the tail (`Paragraph::concat`), so a one-paragraph paste
    /// creates none. That original mark then has the last pasted
    /// paragraph's look (issue #1085), which is a recorded change like a
    /// command's. Rejecting the result removes the text and merges the
    /// paragraphs back; accepting keeps everything.
    pub fn tracked_insert_rich_blocks(
        &self,
        at: LogicalPos,
        blocks_in: &[Block],
        author: &str,
        date: &str,
    ) -> (Self, LogicalPos) {
        /* Issue #378 — fitted to the nesting bound FIRST (as
        `insert_rich_blocks` would), so the marks counted below are the
        blocks actually pasted. */
        let fitted = crate::nesting::fit_fragment_at(blocks_in, &at.path);
        let blocks_in: &[Block] = &fitted;
        let stamped: Vec<Block> = blocks_in
            .iter()
            .map(|b| stamp_inserted(b, author, date))
            .collect();
        let target = self.rich_paste_target(&at);
        let above = target
            .as_ref()
            .is_some_and(|(t, at)| self.paste_goes_above(t, *at, blocks_in));
        let (mut out, caret) = self.insert_rich_blocks(at, &stamped);
        let Some((PathStep::Block(idx), container)) =
            target.as_ref().and_then(|(t, _)| t.steps.split_last())
        else {
            return (out, caret);
        };
        /* The created marks, by their block index in the container (the
        layout `insert_rich_blocks` builds): the head at `idx`, the
        opening table (when the paste opens with one) after it, then the
        middle blocks; the last pasted block ends at the original mark.
        Issue #617 — a table that goes above the target takes the head's
        place, so there is no head and no mark of one. */
        let n = blocks_in.len();
        let opens_with_paragraph = matches!(blocks_in.first(), Some(Block::Paragraph(_)));
        let mut created = Vec::new();
        if !above && (n >= 2 || !opens_with_paragraph) {
            created.push(*idx);
        }
        let first_middle = idx + 1 + u32::from(!opens_with_paragraph && !above);
        let middles = blocks_in.get(1..n.saturating_sub(1)).unwrap_or(&[]);
        created.extend(
            (first_middle..)
                .zip(middles)
                .filter(|(_, b)| matches!(b, Block::Paragraph(_)))
                .map(|(k, _)| k),
        );
        let mut blocks = out.blocks.clone();
        for i in created {
            let _ = mutate_paragraph_in_top(&mut blocks, &child(container, i), |p| {
                p.mark_revisions = vec![mark_change(RevisionKind::Insert, author, date)];
            });
        }
        if let Some(was) = target.as_ref().and_then(|(t, _)| self.paragraph_at_path(t)) {
            let _ = mutate_paragraph_in_top(&mut blocks, &caret.path, |p| {
                p.settle_replaced_props(was, ReviewStamp { author, date });
            });
        }
        out.blocks = blocks;
        (out, caret)
    }

    /// Sprint 14 (#14) / issues #298 / #365 — a deletion with review mode
    /// on, over any range between two paragraphs:
    ///
    /// - text: per paragraph (the head's tail, every whole middle
    ///   paragraph, the last one's head), bytes inside one of `author`'s
    ///   own pending insertions are removed outright (deleting your own
    ///   pending edit undoes it — the #265 path), bytes already deleted
    ///   stay as they are, the rest is marked `Delete` by `author`
    ///   (coalescing with an adjacent deletion of theirs);
    /// - paragraph marks the range swallows: a mark `author` inserted
    ///   (a tracked Enter of theirs, issue #301) is removed — the two
    ///   paragraphs merge — and every other one is marked `Delete`
    ///   (next to an insertion by someone else, issue #303), unless
    ///   already deleted. Issue #365 — a mark is swallowed when the
    ///   paragraph it would merge with on accept (the next one, past any
    ///   table the range deletes whole) is inside the range;
    /// - issue #365 — table rows, Word's way: a range that crosses a row
    ///   boundary (or enters a table from outside) deletes every row it
    ///   touches WHOLE — the row is marked deleted (`<w:trPr><w:del/>`)
    ///   and its cells' contents like text above (a nested table's rows
    ///   marked too); a row `author` inserted is removed outright. A
    ///   range across cells of ONE row deletes each cell's sub-range,
    ///   with no structural change. A range from body text into a table
    ///   is the body part plus the whole rows it reaches.
    ///
    /// Accepting the result removes the text and rows and merges the
    /// paragraphs ([`Self::resolve_all_revisions`]); rejecting restores
    /// everything. `start` stays put; `end` is returned where it landed.
    /// An end that addresses no paragraph is refused
    /// ([`TrackedEditError`]) — never silently ignored.
    pub fn try_tracked_delete_range(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        author: &str,
        date: &str,
    ) -> Result<TrackedDeletion, TrackedEditError> {
        self.try_tracked_delete_range_rows(start, end, author, date, RowDelete::Remove)
    }

    /// Issue #615 — [`Self::try_tracked_delete_range`] with the key's
    /// intent for the rows of a table the range ENTERS from outside (one
    /// end inside it): [`RowDelete::Remove`] (Backspace, Cut) marks those
    /// rows deleted (the #365 rule); [`RowDelete::Clear`] (Delete, and a
    /// replace: #756) marks the CONTENTS of every cell of those rows deleted
    /// instead and leaves the rows alone, so accepting it clears the cells
    /// exactly as the untracked Delete does (`range_delete.rs`). Rows of a
    /// table the range brackets, and rows inside one table, are marked
    /// deleted either way.
    pub fn try_tracked_delete_range_rows(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        author: &str,
        date: &str,
        rows: RowDelete,
    ) -> Result<TrackedDeletion, TrackedEditError> {
        let (start, end) = order_positions(start, end);
        if self.paragraph_at_path(&start.path).is_none()
            || self.paragraph_at_path(&end.path).is_none()
        {
            return Err(TrackedEditError::NoParagraph);
        }
        /* Issue #1110 — what is left looks as without review mode. */
        let like = self.look_behind_deletion(&start, &end);
        let mut out = self.clone();
        let (start, end) = out.tracked_delete_between(&start, &end, author, date, rows)?;
        let (start, end) = (out.settle_pos(start), out.settle_pos(end));
        let out = out.with_look_behind_deletion(&start, like, ReviewStamp { author, date });
        Ok(TrackedDeletion {
            doc: out.with_list_markers_refreshed(),
            start,
            end,
        })
    }

    /// [`Self::try_tracked_delete_range`]'s dispatch on where the two
    /// (ordered, paragraph-addressing) ends meet: one container, or
    /// different cells of one table. Returns where the ends landed.
    fn tracked_delete_between(
        &mut self,
        start: &LogicalPos,
        end: &LogicalPos,
        author: &str,
        date: &str,
        rows: RowDelete,
    ) -> Result<(LogicalPos, LogicalPos), TrackedEditError> {
        let (ss, es) = (&start.path.steps, &end.path.steps);
        let common = ss.iter().zip(es).take_while(|(a, b)| a == b).count();
        match (ss.get(common), es.get(common)) {
            /* One paragraph. */
            (None, None) => match ss.split_last() {
                Some((PathStep::Block(i), container)) => {
                    Ok(self.tracked_delete_in(container, (*i, *i), start, end, author, date, rows))
                }
                _ => Err(TrackedEditError::NoParagraph),
            },
            /* Blocks `s ..= e` of one container (either end may lie in a
            table among them). */
            (Some(PathStep::Block(s)), Some(PathStep::Block(e))) => {
                Ok(self.tracked_delete_in(&ss[..common], (*s, *e), start, end, author, date, rows))
            }
            /* Different cells of the table at `ss[..common]`. */
            (
                Some(PathStep::Cell { row: r1, col: c1 }),
                Some(PathStep::Cell { row: r2, col: _ }),
            ) => {
                let table = BlockPath {
                    steps: ss[..common].to_vec(),
                };
                if r1 == r2 {
                    self.tracked_delete_across_cells(&table, *r1, *c1, start, end, author, date)
                } else {
                    let (r1, r2) = (*r1, *r2);
                    self.mark_rows_deleted(&table, r1, r2, author, date);
                    Ok((start.clone(), end.clone()))
                }
            }
            _ => Err(TrackedEditError::NoParagraph),
        }
    }

    /// Issue #365 — a range across cells `c1 ..` of row `row` of `table`
    /// (both ends in that row): each cell's sub-range — the first cell
    /// from `start` to its end, the middle ones whole, the last one from
    /// its start to `end` — deleted like a range of its own (each cell is
    /// its own container: no structural change).
    #[allow(clippy::too_many_arguments)]
    fn tracked_delete_across_cells(
        &mut self,
        table: &BlockPath,
        row: u32,
        c1: u32,
        start: &LogicalPos,
        end: &LogicalPos,
        author: &str,
        date: &str,
    ) -> Result<(LogicalPos, LogicalPos), TrackedEditError> {
        let d = table.steps.len();
        let Some(PathStep::Cell { col: c2, .. }) = end.path.steps.get(d) else {
            return Err(TrackedEditError::NoParagraph);
        };
        let mut end_at = end.clone();
        /* From the last cell back, so the end's report is taken first and
        no earlier cell's edit can move it. */
        for c in (c1..=*c2).rev() {
            let cell = child_cell(table, row, c);
            let (Some(first), Some(last)) = (
                self.cell_text_edge(&cell, false),
                self.cell_text_edge(&cell, true),
            ) else {
                continue;
            };
            let from = if c == c1 { start.clone() } else { first };
            let to = if c == *c2 { end.clone() } else { last };
            /* Inside one table: the #365 rules, whatever the key. */
            let (_, landed) =
                self.tracked_delete_between(&from, &to, author, date, RowDelete::Remove)?;
            if c == *c2 {
                end_at = landed;
            }
        }
        Ok((start.clone(), end_at))
    }

    /// The first paragraph start (`at_end == false`) or the last paragraph
    /// end directly inside the cell container `cell` (its steps lead into
    /// the cell's block list).
    fn cell_text_edge(&self, cell: &BlockPath, at_end: bool) -> Option<LogicalPos> {
        let blocks = crate::parent_container_snapshot(self, &child(&cell.steps, 0))?;
        let mut paras = blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.as_paragraph().map(|p| (i as u32, p)));
        let (i, p) = if at_end {
            paras.next_back()?
        } else {
            paras.next()?
        };
        let offset = if at_end { p.text.len() as u32 } else { 0 };
        Some(LogicalPos::new(child(&cell.steps, i), offset))
    }

    /// Blocks `s ..= e` of `container` (its steps lead into the block
    /// list): `start` lies in block `s` — the paragraph itself, or deep
    /// inside a table there — and `end` in block `e`. Text, swallowed
    /// marks and whole rows are recorded from the back, so a merge or a
    /// removed table never shifts a block still to visit. Returns where
    /// the ends landed (`start` never moves). Issue #615 — with
    /// [`RowDelete::Clear`] the rows of a table the range enters (one end
    /// inside it) keep their place and their cells' contents are recorded
    /// as deleted ([`Self::tracked_clear_rows`]).
    #[allow(clippy::too_many_arguments)]
    fn tracked_delete_in(
        &mut self,
        container: &[PathStep],
        (s, e): (u32, u32),
        start: &LogicalPos,
        end: &LogicalPos,
        author: &str,
        date: &str,
        rows: RowDelete,
    ) -> (LogicalPos, LogicalPos) {
        let d = container.len();
        let row_of = |pos: &LogicalPos| match pos.path.steps.get(d + 1) {
            Some(PathStep::Cell { row, .. }) => Some(*row),
            _ => None,
        };
        let (start_row, end_row) = (row_of(start), row_of(end));
        let Some(blocks) = crate::parent_container_snapshot(self, &child(container, 0)) else {
            return (start.clone(), end.clone());
        };
        let is_para = |i: u32| matches!(blocks.get(i as usize), Some(Block::Paragraph(_)));
        /* The last paragraph a swallowed mark may merge into: `e` itself,
        or — when the range ends inside a table — the one before it. */
        let limit = if end_row.is_none() {
            Some(e)
        } else {
            e.checked_sub(1)
        };
        let swallowed =
            |i: u32| limit.is_some_and(|limit| (i + 1..=limit).find(|&j| is_para(j)).is_some());
        let snap = |pos: &LogicalPos| {
            self.paragraph_at_path(&pos.path)
                .map_or(pos.offset, |p| p.snap_offset(pos.offset))
        };
        let (s_off, e_off) = (snap(start), snap(end));
        /* Issue #755 — the untracked rule (#615, `range_delete.rs`): a
        range from the very START of a paragraph into a table runs past
        the mark in front of the table too, so that paragraph goes —
        unless its mark ends a section (the break would go with it) or
        nothing would hold the caret (the entered table goes whole and no
        paragraph follows it). Its mark is recorded as deleted, so the
        accepted deletion matches the untracked one (the resolver drops
        the emptied paragraph in front of the table). */
        let front_mark = limit.filter(|&l| {
            let Some(Block::Paragraph(front)) = blocks.get(l as usize) else {
                return false;
            };
            let table_goes_whole = rows == RowDelete::Remove
                && match (blocks.get(e as usize), end_row) {
                    (Some(Block::Table(t)), Some(r)) => r + 1 >= t.rows.len() as u32,
                    _ => false,
                };
            start_row.is_none()
                && s_off == 0
                && end_row.is_some()
                && l >= s
                && front.section_end.is_none()
                && (!table_goes_whole || is_para(e + 1))
        });
        let mut end_idx = e;
        let mut end_off = e_off;
        let at = |i: u32| child(container, i);
        for i in (s..=e).rev() {
            match blocks.get(i as usize) {
                Some(Block::Paragraph(_)) => {
                    /* 1. Its text. */
                    let path = at(i);
                    let len = self
                        .paragraph_at_path(&path)
                        .map_or(0, |p| p.text.len() as u32);
                    let from = if i == s && start_row.is_none() {
                        s_off
                    } else {
                        0
                    };
                    let to = if i == e && end_row.is_none() {
                        e_off
                    } else {
                        len
                    };
                    for edit in self.tracked_delete_text(&path, from, to, author, date) {
                        if i == end_idx && end_row.is_none() {
                            end_off -= edit.removed;
                        }
                    }
                    /* 2. Its mark, when the range swallows it (issue
                    #755: or runs past it into the table after it). */
                    if i < e && (swallowed(i) || front_mark == Some(i)) {
                        let head_len = self
                            .paragraph_at_path(&path)
                            .map_or(0, |p| p.text.len() as u32);
                        if self.delete_mark(container, i, author, date) {
                            if end_row.is_none() && end_idx == i + 1 {
                                end_off += head_len;
                                end_idx = i;
                            } else {
                                end_idx -= 1;
                            }
                        }
                    }
                }
                Some(Block::Table(t)) => {
                    let Some(last) = (t.rows.len() as u32).checked_sub(1) else {
                        continue;
                    };
                    let from = if i == s { start_row.unwrap_or(0) } else { 0 };
                    let to = if i == e {
                        end_row.unwrap_or(last)
                    } else {
                        last
                    };
                    let entered = (i == s && start_row.is_some()) || (i == e && end_row.is_some());
                    if rows == RowDelete::Clear && entered {
                        self.tracked_clear_rows(&at(i), from, to, author, date);
                    } else if self.mark_rows_deleted(&at(i), from, to, author, date) && end_idx > i
                    {
                        end_idx -= 1;
                    }
                }
                None => {}
            }
        }
        let end_at = if end_row.is_none() {
            LogicalPos::new(at(end_idx), end_off)
        } else {
            let mut steps = end.path.steps.clone();
            steps[d] = PathStep::Block(end_idx);
            LogicalPos::new(BlockPath { steps }, end.offset)
        };
        (LogicalPos::new(start.path.clone(), s_off), end_at)
    }

    /// Record the tracked deletion of bytes `[from, to)` of the paragraph
    /// at `path` (see [`tracked_delete_span`]); the comment anchors and
    /// source markup follow every edit. Returns the edits performed.
    pub(crate) fn tracked_delete_text(
        &mut self,
        path: &BlockPath,
        from: u32,
        to: u32,
        author: &str,
        date: &str,
    ) -> Vec<TextEdit> {
        if from >= to {
            return Vec::new();
        }
        let mut edits = Vec::new();
        /* In place: a deletion over many cells of one table clones the
        table once. */
        let _ = mutate_paragraph_in_top(&mut self.blocks, path, |p| {
            edits = tracked_delete_span(p, from, to, author, date);
        });
        for edit in &edits {
            self.remap_text_edit_record(path, *edit);
        }
        edits
    }

    /// The mark of paragraph `i` of `container` is swallowed by a tracked
    /// deletion: `author`'s own inserted mark is removed (the paragraph
    /// merges with the next one — `true`), any other one is marked
    /// `Delete` unless already deleted.
    pub(crate) fn delete_mark(
        &mut self,
        container: &[PathStep],
        i: u32,
        author: &str,
        date: &str,
    ) -> bool {
        let path = child(container, i);
        let Some(head) = self.paragraph_at_path(&path) else {
            return false;
        };
        let own = head
            .mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::Insert && r.author == author);
        let dead = head
            .mark_revisions
            .iter()
            .any(|r| matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom));
        /* Issue #1219 — the mark that stays was there before: how its paragraph
        was set is recorded where that runs on in one that is set otherwise. */
        let stays = self
            .paragraph_at_path(&child(container, i + 1))
            .filter(|p| {
                let new = |r: &Revision| r.kind == RevisionKind::Insert && r.author == author;
                own && !p.mark_revisions.iter().any(new)
            })
            .cloned();
        if own && self.take_back_mark(container, i) {
            if let Some(was) = stays {
                let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                    p.settle_joined_props(&was, ReviewStamp { author, date });
                });
            }
            return true;
        }
        if !dead {
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                p.mark_revisions
                    .push(mark_change(RevisionKind::Delete, author, date));
                p.dirty = true;
            });
        }
        false
    }

    /// Issue #756 — this tree with the mark of the paragraph at `para`
    /// recorded as deleted by `review`'s author. `None` at a path that is
    /// no paragraph.
    pub(crate) fn with_mark_recorded_deleted(
        &self,
        para: &BlockPath,
        review: ReviewStamp<'_>,
    ) -> Option<Self> {
        let mut out = self.clone();
        mutate_paragraph_in_top(&mut out.blocks, para, |p| {
            p.mark_revisions.push(mark_change(
                RevisionKind::Delete,
                review.author,
                review.date,
            ));
            p.dirty = true;
        })?;
        Some(out)
    }

    /// Issue #365 — delete rows `from ..= to` of the table at `table`
    /// whole, with review mode on: each row is marked deleted by `author`
    /// (`<w:trPr><w:del/>`, unless already deleted) and its contents
    /// recorded as deleted — every paragraph of its cells like text (the
    /// reviewer's own insertions removed), every mark but each cell's
    /// last swallowed, a nested table's rows (and, issue #440, its text)
    /// deleted the same way, down to [`crate::MAX_TABLE_NESTING`]
    /// levels. A row `author` inserted is removed outright. `true` when
    /// the table itself left its container (every row was such a row).
    pub(crate) fn mark_rows_deleted(
        &mut self,
        table: &BlockPath,
        from: u32,
        to: u32,
        author: &str,
        date: &str,
    ) -> bool {
        let Some(t) = self.table_at_path(table) else {
            return false;
        };
        let to = to.min((t.rows.len() as u32).saturating_sub(1));
        let mut own = Vec::new();
        let mut marked = Vec::new();
        let mut t = t.clone();
        for r in from..=to {
            let Some(row) = t.rows.get_mut(r as usize) else {
                continue;
            };
            let revs = &mut row.props.revisions;
            if revs
                .iter()
                .any(|x| x.kind == RevisionKind::Insert && x.author == author)
            {
                own.push(r);
                continue;
            }
            if !revs.iter().any(|x| x.kind == RevisionKind::Delete) {
                revs.push(mark_change(RevisionKind::Delete, author, date));
            }
            marked.push((r, row.cells.len() as u32));
        }
        t.dirty = true;
        t.source_xml = None;
        let mut top = self.blocks.clone();
        let _ = crate::replace_block_in_top(&mut top, table, Block::Table(t));
        self.blocks = top;
        /* The contents of every marked row, cell by cell (issue #440 —
        at every depth the revision walkers reach). */
        for (r, cells) in marked {
            for c in 0..cells {
                self.tracked_delete_cell_content(table, r, c, author, date);
            }
        }
        self.remove_table_rows(table, &own)
    }

    /// Issue #615 — the tracked Delete over rows `from ..= to` of the table
    /// at `table`, which a range entered from outside: the rows stay
    /// (nothing marks them deleted) and the content of every cell of them
    /// is recorded as deleted ([`Self::tracked_delete_cell_content`]), so
    /// accepting the deletion leaves each cell one empty paragraph — the
    /// untracked Delete's clear.
    fn tracked_clear_rows(
        &mut self,
        table: &BlockPath,
        from: u32,
        to: u32,
        author: &str,
        date: &str,
    ) {
        let Some(t) = self.table_at_path(table) else {
            return;
        };
        let widths: Vec<(u32, u32)> = (from..=to)
            .filter_map(|r| Some((r, t.rows.get(r as usize)?.cells.len() as u32)))
            .collect();
        for (r, cells) in widths {
            for c in 0..cells {
                self.tracked_delete_cell_content(table, r, c, author, date);
            }
        }
    }

    /// Issue #618 — the tracked deletion over the cell rectangle
    /// `rows.0..=rows.1` x `cols.0..=cols.1` (grid columns) of the table at
    /// `table`: the contents of exactly those cells
    /// ([`Self::cell_rect_targets`], the one rectangle resolution) are
    /// recorded as deleted, the cells and rows stay unmarked. Accepted, it
    /// is the untracked clear ([`Self::clear_cell_rect`]). Both ends of the
    /// result are where that leaves the caret, the start of the rectangle's
    /// first cell. `None` when the rectangle holds no cell.
    pub fn tracked_delete_cell_rect(
        &self,
        table: &BlockPath,
        rows: (u32, u32),
        cols: (u32, u32),
        author: &str,
        date: &str,
    ) -> Option<TrackedDeletion> {
        let depth = table.steps.len();
        let mut cells: Vec<(u32, u32)> = self
            .cell_rect_targets(table, rows, cols)
            .iter()
            .filter_map(|t| match t.path.steps.get(depth) {
                Some(PathStep::Cell { row, col }) => Some((*row, *col)),
                _ => None,
            })
            .collect();
        cells.dedup();
        self.tracked_delete_cells(table, &cells, author, date)
    }

    /// Issue #618 — the tracked deletion of ONE cell's content, the cell at
    /// `cell` (its steps end in the `Cell`): a selection that covers exactly
    /// it, a nested table in it included, whichever cells of that table the
    /// selection's ends are in.
    pub fn tracked_delete_cell(
        &self,
        cell: &BlockPath,
        author: &str,
        date: &str,
    ) -> Option<TrackedDeletion> {
        let (PathStep::Cell { row, col }, table) = cell.steps.split_last()? else {
            return None;
        };
        let table = BlockPath {
            steps: table.to_vec(),
        };
        self.tracked_delete_cells(&table, &[(*row, *col)], author, date)
    }

    /// The contents of `cells` of the table at `table` recorded as deleted
    /// ([`Self::tracked_delete_cell_content`]).
    fn tracked_delete_cells(
        &self,
        table: &BlockPath,
        cells: &[(u32, u32)],
        author: &str,
        date: &str,
    ) -> Option<TrackedDeletion> {
        let &(r0, c0) = cells.first()?;
        let mut out = self.clone();
        for &(r, c) in cells {
            out.tracked_delete_cell_content(table, r, c, author, date);
        }
        let (home, _) = out.cell_paragraph_bounds(&child_cell(table, r0, c0))?;
        let home = LogicalPos::new(home, 0);
        Some(TrackedDeletion {
            doc: out.with_list_markers_refreshed(),
            start: home.clone(),
            end: home,
        })
    }

    /// Record the content of cell `(r, c)` of the table at `table` as
    /// deleted: every paragraph like text (the reviewer's own insertions
    /// removed), every mark but the cell's last swallowed, a nested
    /// table's rows marked deleted ([`Self::mark_rows_deleted`]) down to
    /// [`crate::MAX_TABLE_NESTING`] levels (issue #440).
    pub(crate) fn tracked_delete_cell_content(
        &mut self,
        table: &BlockPath,
        r: u32,
        c: u32,
        author: &str,
        date: &str,
    ) {
        let inner_depth = crate::revisions::table_depth(&table.steps) + 1;
        let cell = child_cell(table, r, c);
        let Some(blocks) = crate::parent_container_snapshot(self, &child(&cell.steps, 0)) else {
            return;
        };
        let n = blocks.len() as u32;
        for k in (0..n).rev() {
            let path = child(&cell.steps, k);
            match &blocks[k as usize] {
                Block::Paragraph(p) => {
                    let len = p.text.len() as u32;
                    self.tracked_delete_text(&path, 0, len, author, date);
                    if k + 1 < n {
                        self.delete_mark(&cell.steps, k, author, date);
                    }
                }
                Block::Table(inner) if inner_depth < crate::MAX_TABLE_NESTING => {
                    let rows = inner.rows.len() as u32;
                    if rows > 0 {
                        self.mark_rows_deleted(&path, 0, rows - 1, author, date);
                    }
                }
                Block::Table(_) => {}
            }
        }
    }

    /// `pos` if it still addresses a paragraph (offset snapped), else the
    /// nearest paragraph of the same container: the start of the first
    /// one at or after its block, else the end of the last one before.
    fn settle_pos(&self, pos: LogicalPos) -> LogicalPos {
        if let Some(p) = self.paragraph_at_path(&pos.path) {
            let offset = p.snap_offset(pos.offset);
            return LogicalPos::new(pos.path, offset);
        }
        let mut steps = pos.path.steps.clone();
        while let Some(PathStep::Block(i)) = steps.pop() {
            if let Some(blocks) = crate::parent_container_snapshot(self, &child(&steps, 0)) {
                let found = (i as usize..blocks.len())
                    .find(|&k| blocks[k].as_paragraph().is_some())
                    .map(|k| LogicalPos::new(child(&steps, k as u32), 0))
                    .or_else(|| {
                        (0..(i as usize).min(blocks.len())).rev().find_map(|k| {
                            blocks[k].as_paragraph().map(|p| {
                                LogicalPos::new(child(&steps, k as u32), p.text.len() as u32)
                            })
                        })
                    });
                if let Some(found) = found {
                    return found;
                }
            }
            /* Up one container: drop the `Cell` step too. */
            if !matches!(steps.pop(), Some(PathStep::Cell { .. })) {
                break;
            }
        }
        pos
    }
}

/// Issue #442 — STRUCTURAL edits made by command with review mode on,
/// recorded the way Word records them, so Accept / Reject (all, or the
/// single row in the review pane) resolve them through the ordinary
/// resolver ([`DocumentTree::resolve_revisions`]) and the writer saves
/// them as `<w:trPr><w:ins/>` / `<w:del/>` and `<w:pPr><w:rPr><w:ins/>`:
///
/// - an inserted row is an inserted row (`RowProperties::revisions` +=
///   `Insert`); rejecting removes it;
/// - a deleted row is marked deleted whole, its contents as deleted text
///   ([`DocumentTree::mark_rows_deleted`], the #365 tracked-range path) —
///   or, when the reviewer inserted it, removed outright;
/// - an inserted table is a pasted table (every row inserted, every cell
///   paragraph break inserted — the #366 `stamp_inserted` rule); when the
///   table needs a paragraph after it, that paragraph is made by a tracked
///   split of the paragraph in front ([`DocumentTree::tracked_split_paragraph`]),
///   so rejecting merges the two back and restores the document exactly;
/// - a section break is a tracked paragraph split whose new mark carries
///   the break: rejecting removes the mark, and the text joins the
///   following section (the #367 merge rule).
impl DocumentTree {
    /// [`Self::insert_row`] with review mode on: the new row (at `at`,
    /// clamped to the row count) is recorded as inserted by `author`.
    pub fn tracked_insert_row(
        &self,
        table_path: BlockPath,
        at: usize,
        author: &str,
        date: &str,
    ) -> Self {
        /* Issue #562 — `table_path` addresses its table at any depth,
        as `insert_row` resolves it. */
        let Some(rows) = self.table_at_path(&table_path).map(|t| t.rows.len()) else {
            return self.clone();
        };
        let landed = at.min(rows);
        let tp = table_path.clone();
        let mut out = self.insert_row(table_path, at);
        out.stamp_rows_inserted(&tp, landed..landed + 1, author, date);
        out
    }

    /// [`Self::delete_row`] with review mode on.
    pub fn tracked_delete_row(
        &self,
        table_path: BlockPath,
        row: u32,
        author: &str,
        date: &str,
    ) -> Self {
        self.tracked_delete_rows(table_path, (row, row), author, date)
    }

    /// [`Self::delete_rows`] with review mode on: rows `from ..= to` are
    /// marked deleted by `author` with their contents (a row they inserted
    /// is removed outright). A first row past the table is a no-op.
    pub fn tracked_delete_rows(
        &self,
        table_path: BlockPath,
        (from, to): (u32, u32),
        author: &str,
        date: &str,
    ) -> Self {
        if self
            .table_at_path(&table_path)
            .is_none_or(|t| from as usize >= t.rows.len())
        {
            return self.clone();
        }
        let mut out = self.clone();
        out.mark_rows_deleted(&table_path, from, to, author, date);
        /* Issue #741 — the reviewer's own inserted row goes outright: list
        items after it renumber at once. */
        out.with_list_markers_refreshed()
    }

    /// Issue #757 — [`Self::delete_whole_table`] with review mode on: every
    /// row of the table at `table` is marked deleted with its contents
    /// ([`Self::mark_rows_deleted`], the #365 path), so accepting removes
    /// the table and rejecting restores it. The ends come back as the
    /// table's first and last positions. A table whose every row `author`
    /// inserted was never in the original: it goes outright, both ends
    /// where the untracked deletion puts the caret. `None` when `table`
    /// addresses no table.
    pub fn tracked_delete_whole_table(
        &self,
        table: &BlockPath,
        author: &str,
        date: &str,
    ) -> Option<TrackedDeletion> {
        let t = self.table_at_path(table)?;
        let last = (t.rows.len() as u32).checked_sub(1)?;
        let own = t.rows.iter().all(|r| {
            r.props
                .revisions
                .iter()
                .any(|x| x.kind == RevisionKind::Insert && x.author == author)
        });
        if own {
            let (doc, caret) = self.delete_whole_table(table)?;
            return Some(TrackedDeletion {
                doc,
                start: caret.clone(),
                end: caret,
            });
        }
        let mut out = self.clone();
        out.mark_rows_deleted(table, 0, last, author, date);
        let start = out.first_position_in(table)?;
        let end = out.last_position_in(table)?;
        Some(TrackedDeletion {
            doc: out.with_list_markers_refreshed(),
            start,
            end,
        })
    }

    /// [`Self::insert_table`] with review mode on (module docs above): the
    /// table lands at the same block position as the untracked insert —
    /// in the body or, issue #563, in a table cell at any depth
    /// ([`Self::resolve_block_insert`]; a position that does not resolve
    /// is a no-op, like the untracked insert).
    pub fn tracked_insert_table(
        &self,
        at: BlockPath,
        rows: u32,
        cols: u32,
        author: &str,
        date: &str,
    ) -> Self {
        self.tracked_insert_table_seeded(at, rows, cols, author, date, &crate::TableSeed::default())
    }

    /// [`Self::tracked_insert_table`] whose new paragraphs take `seed`
    /// ([`Self::insert_table_seeded`], issues #771 / #779).
    pub fn tracked_insert_table_seeded(
        &self,
        at: BlockPath,
        rows: u32,
        cols: u32,
        author: &str,
        date: &str,
        seed: &crate::TableSeed,
    ) -> Self {
        let Ok((container, idx)) = self.resolve_block_insert(&at) else {
            return self.clone();
        };
        let idx = idx as u32;
        let path_at = |i: u32| crate::block_path_in(&container, i);
        let needs_trailing = !matches!(self.block_at(&path_at(idx)), Some(Block::Paragraph(_)));
        let prev = idx
            .checked_sub(1)
            .and_then(|i| self.paragraph_at_path(&path_at(i)));
        let mut out = match (needs_trailing, prev) {
            /* Split the paragraph in front at its end: its text keeps a new
            (inserted) mark, the original mark moves to the empty paragraph
            that now follows the table. */
            (true, Some(p)) => {
                let end = LogicalPos::new(path_at(idx - 1), p.text.len() as u32);
                self.tracked_split_paragraph(end, author, date)
                    .insert_table_seeded(path_at(idx), rows, cols, seed)
            }
            (true, None) => {
                /* No paragraph in front: the escape paragraph is new
                content of its own. */
                let mut out = self.insert_table_seeded(path_at(idx), rows, cols, seed);
                let mut blocks = out.blocks.clone();
                let _ = mutate_paragraph_in_top(&mut blocks, &path_at(idx + 1), |p| {
                    p.mark_revisions = vec![mark_change(RevisionKind::Insert, author, date)];
                });
                out.blocks = blocks;
                out
            }
            (false, _) => self.insert_table_seeded(path_at(idx), rows, cols, seed),
        };
        if let Some(Block::Table(t)) = out.block_at(&path_at(idx)) {
            let stamped = stamp_inserted(&Block::Table(t.clone()), author, date);
            let mut blocks = out.blocks.clone();
            let _ = crate::replace_block_in_top(&mut blocks, &path_at(idx), stamped);
            out.blocks = blocks;
        }
        out
    }

    /// [`Self::insert_section_break_at`] with review mode on: the mark that
    /// now ends the first half — the one carrying the new break — is
    /// recorded as inserted by `author`. A position the untracked insert
    /// refuses (inside a table cell) leaves the tree unchanged.
    pub fn tracked_insert_section_break_at(
        &self,
        at: LogicalPos,
        kind: crate::SectionType,
        author: &str,
        date: &str,
    ) -> Self {
        let mut out = self.insert_section_break_at(at.clone(), kind);
        if out.blocks.len() == self.blocks.len() {
            return out;
        }
        let mut blocks = out.blocks.clone();
        let _ = mutate_paragraph_in_top(&mut blocks, &at.path, |p| {
            if p.section_end.is_some() {
                p.mark_revisions
                    .push(mark_change(RevisionKind::Insert, author, date));
            }
        });
        out.blocks = blocks;
        out
    }

    /// Record rows `rows` of the table at `table` as inserted by `author`.
    pub(crate) fn stamp_rows_inserted(
        &mut self,
        table: &BlockPath,
        rows: std::ops::Range<usize>,
        author: &str,
        date: &str,
    ) {
        let Some(t) = self.table_at_path(table) else {
            return;
        };
        let mut t = t.clone();
        for r in rows {
            if let Some(row) = t.rows.get_mut(r) {
                row.props
                    .revisions
                    .push(mark_change(RevisionKind::Insert, author, date));
            }
        }
        t.dirty = true;
        t.source_xml = None;
        let mut top = self.blocks.clone();
        let _ = crate::replace_block_in_top(&mut top, table, Block::Table(t));
        self.blocks = top;
    }
}

/// `table` + `Cell { row, col }`: the steps leading into a cell's blocks.
fn child_cell(table: &BlockPath, row: u32, col: u32) -> BlockPath {
    let mut steps = table.steps.clone();
    steps.push(PathStep::Cell { row, col });
    BlockPath { steps }
}

/// Issue #366 — `block` as pasted new text by `author`: every paragraph
/// (table cells included) one `Insert` over its whole text, whatever
/// revisions the fragment carried. Inside a pasted table every cell
/// paragraph's mark but the cell's last (which ends the cell) is a
/// pasted paragraph break — an inserted mark; a top-level paragraph's
/// mark is the paste's business ([`DocumentTree::insert_rich_blocks`]
/// strips fragment marks).
pub(crate) fn stamp_inserted(block: &Block, author: &str, date: &str) -> Block {
    match block {
        Block::Paragraph(p) => {
            let mut p = p.clone();
            let len = p.text.len() as u32;
            p.revisions = if len > 0 {
                vec![Revision {
                    start: 0,
                    end: len,
                    ..mark_change(RevisionKind::Insert, author, date)
                }]
            } else {
                Vec::new()
            };
            p.dirty = true;
            Block::Paragraph(p)
        }
        Block::Table(t) => {
            let mut t = t.clone();
            /* Issue #365 — a pasted row is an inserted row
            (`<w:trPr><w:ins/>`): rejecting the paste removes it. */
            for row in t.rows.iter_mut() {
                row.props.revisions = vec![mark_change(RevisionKind::Insert, author, date)];
            }
            for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                stamp_container_inserted(&mut cell.blocks, author, date);
            }
            t.dirty = true;
            t.source_xml = None;
            Block::Table(t)
        }
    }
}

/// [`stamp_inserted`] for all that is in a cell or a note: the last mark ends
/// the container, every other one was pasted too.
pub(crate) fn stamp_container_inserted(blocks: &mut [Block], author: &str, date: &str) {
    let n = blocks.len();
    for (i, b) in blocks.iter_mut().enumerate() {
        let mut stamped = stamp_inserted(b, author, date);
        if let Block::Paragraph(p) = &mut stamped {
            p.mark_revisions = if i + 1 < n {
                vec![mark_change(RevisionKind::Insert, author, date)]
            } else {
                Vec::new()
            };
        }
        *b = stamped;
    }
}

/// `container` + `Block(i)`.
fn child(container: &[PathStep], i: u32) -> BlockPath {
    let mut steps = container.to_vec();
    steps.push(PathStep::Block(i));
    BlockPath { steps }
}

/// Record the tracked deletion of bytes `[s, e)` of `para` by `author`
/// (see [`DocumentTree::try_tracked_delete_range`]); returns the text
/// edits performed, in order, for the caller's comment-anchor remap.
pub(crate) fn tracked_delete_span(
    para: &mut Paragraph,
    s: u32,
    e: u32,
    author: &str,
    date: &str,
) -> Vec<TextEdit> {
    let (s, e) = (para.snap_offset(s), para.snap_offset(e));
    if s >= e {
        return Vec::new();
    }
    /* Issue #115 — every boundary the deletion stores is a char boundary,
    whatever offsets an existing revision carries. */
    let snap = |o: u32| crate::snap_offset(&para.text, o);
    let clipped = |r: &Revision| (snap(r.start.max(s)), snap(r.end.min(e)));
    let own = union(
        para.revisions
            .iter()
            .filter(|r| r.kind == RevisionKind::Insert && r.author == author)
            .map(clipped),
    );
    let dead = union(
        para.revisions
            .iter()
            .filter(|r| matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom))
            .map(clipped),
    );
    for (a, b) in subtract(&subtract(&[(s, e)], &own), &dead) {
        mark_deleted(para, a, b, author, date);
    }
    /* Remove the own insertions back to front, so each edit's offsets
    are valid when it runs (and in the order the caller remaps them). */
    let edits = own
        .iter()
        .rev()
        .map(|&(a, b)| crate::revisions::remove_text(para, a, b))
        .collect();
    coalesce_deletions(para, author, date);
    para.dirty = true;
    edits
}

/// Sorted union of the non-empty intervals `it`.
pub(crate) fn union(it: impl Iterator<Item = (u32, u32)>) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = it.filter(|(a, b)| a < b).collect();
    v.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(v.len());
    for (a, b) in v {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// `segments` minus the sorted, disjoint `cuts`.
pub(crate) fn subtract(segments: &[(u32, u32)], cuts: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for &(mut a, b) in segments {
        for &(c, d) in cuts {
            if d <= a || c >= b {
                continue;
            }
            if c > a {
                out.push((a, c));
            }
            a = a.max(d);
        }
        if a < b {
            out.push((a, b));
        }
    }
    out
}

/// Mark `[a, b)` deleted by `author`, growing an adjacent deletion of
/// theirs instead of fragmenting.
fn mark_deleted(para: &mut Paragraph, a: u32, b: u32, author: &str, date: &str) {
    let mine = |r: &&mut Revision| r.kind == RevisionKind::Delete && r.author == author;
    if let Some(left) = para.revisions.iter_mut().filter(mine).find(|r| r.end == a) {
        left.end = b;
        left.date = date.to_owned();
    } else if let Some(right) = para
        .revisions
        .iter_mut()
        .filter(mine)
        .find(|r| r.start == b)
    {
        right.start = a;
        right.date = date.to_owned();
    } else {
        para.revisions.push(Revision {
            start: a,
            end: b,
            ..mark_change(RevisionKind::Delete, author, date)
        });
    }
}

/// Merge `author`'s deletions that became adjacent once their own
/// insertion between them was removed (at least one side engine-minted,
/// so two source revisions keep their ids).
pub(crate) fn coalesce_deletions(para: &mut Paragraph, author: &str, date: &str) {
    let revs = &mut para.revisions;
    let mut mine: Vec<usize> = (0..revs.len())
        .filter(|&i| revs[i].kind == RevisionKind::Delete && revs[i].author == author)
        .collect();
    crate::sort::by_key(&mut mine, |&i| revs[i].start);
    let mut joined = Vec::new();
    let mut left: Option<usize> = None;
    for right in mine {
        match left {
            Some(l)
                if revs[l].end == revs[right].start
                    && (revs[l].id.is_none() || revs[right].id.is_none()) =>
            {
                revs[l].end = revs[right].end;
                revs[l].id = revs[l].id.or(revs[right].id);
                revs[l].date = date.to_owned();
                joined.push(right);
            }
            _ => left = Some(right),
        }
    }
    joined.sort_unstable();
    let mut at = 0..;
    revs.retain(|_| at.next().is_some_and(|i| joined.binary_search(&i).is_err()));
}
