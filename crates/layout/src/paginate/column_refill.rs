//! Issue #1056 — the text of a page in columns ends above the notes of all of
//! them.
//!
//! A note takes its room at the foot of the page when the line with its
//! reference is placed. One that comes with the second column raises the band
//! over the end of the first, which was filled before. So a page whose text
//! reaches into its notes is filled anew when the flow leaves it, by the trial
//! flow that balances a section ([`Paginator::fill_columns`]). What has no
//! room there any more goes first on the next page ([`MovedOn`]), and its
//! notes with it.
//!
//! The notes are taken in one after the other, whole, as long as the lower
//! columns still reach their references. Where they do not, the columns stay as
//! high as they were and end in front of that line, which opens the next page
//! with its note. Measured in Word for the web: with eight lines in a column
//! and room for five above the note, a reference in the third line leaves
//! five and five, one in the twelfth eight and three.

use super::column_balance::{ColumnText, FilledColumns, deepest_bottom};
use super::note_columns::PlacedNotes;
use super::*;

/// What a page had no room for in the end, until the flow puts it on the next
/// one. Nothing waits here between two blocks.
#[derive(Default, Clone)]
pub(super) struct MovedOn {
    /// In flow order.
    blocks: Vec<LayoutBlock>,
    /// The part of the block in the flow that was to be placed next is in
    /// them.
    holds_tail: bool,
}

impl MovedOn {
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Asked once by whoever holds that part.
    pub(super) fn takes_tail(&mut self) -> bool {
        std::mem::take(&mut self.holds_tail)
    }
}

/// A block, or what is left of one, in the flow.
pub(super) struct Waiting {
    pub repush: Repush,
    /// Whether its next attempt counts for the watchdog, and those behind it.
    pub count: bool,
    pub observe: bool,
}

/// The notes of a page, and those that wait for the next one.
type Notes = (Vec<PendingNote>, Vec<NoteCarry>);

fn anchors_in(blocks: &[LayoutBlock]) -> HashSet<NoteAnchor> {
    let anchors = blocks.iter().flat_map(collect_note_anchors);
    anchors.map(|(anchor, _)| anchor).collect()
}

impl Paginator<'_> {
    /// Place the blocks of `queue`, the last one first, each in as many rounds
    /// as it takes (issue #666).
    pub(super) fn flow(&mut self, mut queue: Vec<Waiting>) {
        loop {
            let mut moved = std::mem::take(&mut self.moved_on.blocks);
            if !moved.is_empty() {
                /* The page that was left kept some text: no churn. */
                self.watchdog.begin_block();
            }
            while let Some(block) = moved.pop() {
                let (before, after) = stored_gaps(&block);
                queue.push(Waiting {
                    repush: Repush {
                        block,
                        /* The first one opens the page. */
                        before: if moved.is_empty() { 0.0 } else { before },
                        after,
                    },
                    count: false,
                    observe: false,
                });
            }
            let Some(Waiting {
                repush,
                count,
                observe,
            }) = queue.pop()
            else {
                return;
            };
            let Repush {
                block,
                before,
                after,
            } = repush;
            let mut tail = self.place_step(block, before, after, count, observe);
            if let Some(Repush {
                block: LayoutBlock::Table(t),
                ..
            }) = &mut tail
            {
                self.next_rows(t);
            }
            if tail.is_none()
                && std::mem::take(&mut self.cut_goes_on)
                && let Some(cut) = self.cur_cuts.last_mut()
            {
                cut.end = self.cur_blocks.len();
            }
            if !self.moved_on.takes_tail() {
                queue.extend(tail.map(|repush| Waiting {
                    repush,
                    count: observe,
                    observe,
                }));
            }
        }
    }

    /// Close the page being filled with all of its text on it, or on as many
    /// more as that takes: each holds less of it.
    pub(super) fn close_page(&mut self) {
        self.flush_page();
        while !self.moved_on.is_empty() {
            self.flow(Vec::new());
            self.flush_page();
        }
    }

    /// The text of the active section stands in columns above notes.
    pub(super) fn has_columns_above_notes(&self) -> bool {
        self.columns.is_multi()
            && !self.capped
            && !self.cur_notes.is_empty()
            && self.cur_endnotes.is_empty()
    }

    /// It reaches into them.
    pub(super) fn text_meets_notes(&self) -> bool {
        self.has_columns_above_notes()
            && self.section_bottom() > self.text_foot() + BALANCE_ROOM_EPSILON
    }

    /// Where the deepest column of the active section ends.
    pub(super) fn section_bottom(&self) -> f32 {
        let blocks = self.cur_blocks.get(self.cur_section_start_idx..);
        deepest_bottom(blocks.unwrap_or_default())
    }

    /// Fill the columns of the page being left again, above its notes. What
    /// has no room any more is in [`Self::moved_on`]. `false`: that cannot be
    /// done, and everything stands as it did.
    pub(super) fn fill_columns_again(&mut self) -> bool {
        let Some((text, top)) = self.section_columns() else {
            return false;
        };
        let as_they_were = self.take_notes_off(&anchors_in(&text.blocks));
        let room = self.text_foot() + self.cur_footnote_height - top;
        let (set, placed) = self.fill_above_notes(text, room).unzip();
        self.put_notes_back(placed, as_they_were);
        let Some(set) = set else {
            return false;
        };
        self.stand_in_columns(set.blocks, top);
        if !set.rest.is_empty() {
            self.page_align.fill_page();
        }
        self.moved_on = MovedOn {
            blocks: set.rest,
            holds_tail: self.cut_goes_on,
        };
        true
    }

    /// The active section's text, `blocks`, ends at `bottom` now, higher than
    /// before: a note of it that was cut for want of room has more. When there
    /// is still none for a note behind that one, both stay as they are.
    pub(super) fn set_cut_notes_again(&mut self, blocks: &[LayoutBlock], bottom: f32) {
        let own = anchors_in(blocks);
        let cut = |n: &PendingNote| n.continues_on_next && own.contains(&n.anchor);
        if self.cur_notes.iter().any(cut) {
            let as_they_were = self.take_notes_off(&own);
            let room = self.text_foot() + self.cur_footnote_height - bottom;
            let placed = self.notes_below(room, self.notes_of(blocks));
            self.put_notes_back(placed, as_they_were);
        }
    }

    /// Take the notes `own` off the page. All that were there are handed back.
    fn take_notes_off(&mut self, own: &HashSet<NoteAnchor>) -> Notes {
        let all = (self.cur_notes.clone(), self.footnote_carry.clone());
        self.cur_notes.retain(|n| !own.contains(&n.anchor));
        self.footnote_carry.retain(|c| !own.contains(&c.anchor));
        self.measure_column_notes();
        self.recompute_footnote_height();
        all
    }

    /// The notes of the page are `as_they_were` when no other ones came out.
    fn put_notes_back(&mut self, placed: Option<PlacedNotes>, as_they_were: Notes) {
        if let Some(notes) = placed {
            let carry = self.commit_column_notes(notes);
            self.footnote_carry.extend(carry);
        } else {
            (self.cur_notes, self.footnote_carry) = as_they_were;
        }
        self.recompute_footnote_height();
    }

    /// `text` in columns and the notes it refers to, both in `room`.
    fn fill_above_notes(
        &self,
        mut text: ColumnText,
        room: f32,
    ) -> Option<(FilledColumns, PlacedNotes)> {
        let notes = self.notes_of(&text.blocks);
        let above = |some: &[NoteCarry]| {
            let band = self.band_with(some)?;
            Some(room - band + BALANCE_ROOM_EPSILON)
        };
        /* Each note makes the columns lower: the first ones, as many as are
        reached above all of them. */
        let (mut reached, mut most) = (0, notes.len());
        while reached < most {
            let some = &notes[..(reached + most).div_ceil(2)];
            let height = above(some).filter(|height| *height > 0.0);
            let here = height.map(|h| anchors_in(&self.fill_columns(&text, h).blocks));
            if here.is_some_and(|here| some.iter().all(|n| here.contains(&n.anchor))) {
                reached = some.len();
            } else {
                most = some.len() - 1;
            }
        }
        /* The last ones may go on with the line of the next. The columns are as
        high as without them then; each round has fewer. */
        let mut whole = notes[..reached].to_vec();
        loop {
            let has_room = |a: &NoteAnchor| whole.iter().any(|n| n.anchor == *a);
            let anchors = notes.iter().map(|n| n.anchor);
            text.refused = anchors.filter(|a| !has_room(a)).collect();
            let set = self.fill_columns(&text, above(&whole)?);
            let here = anchors_in(&set.blocks);
            let own = notes.iter().filter(|n| here.contains(&n.anchor));
            let own: Vec<NoteCarry> = own.cloned().collect();
            if own.len() >= whole.len() {
                let placed = self.notes_below(room - set.bottom, own)?;
                return Some((set, placed));
            }
            whole = own;
        }
    }

    /// The whole notes `blocks` refer to, without those that are on the page or
    /// wait for the next one.
    fn notes_of(&self, blocks: &[LayoutBlock]) -> Vec<NoteCarry> {
        let placed = self.cur_notes.iter().map(|n| n.anchor);
        let waiting = self.footnote_carry.iter().map(|c| c.anchor);
        let mut known: HashSet<NoteAnchor> = placed.chain(waiting).collect();
        let mut found = Vec::new();
        for (anchor, marker) in blocks.iter().flat_map(collect_note_anchors) {
            if is_page_band_note(anchor)
                && known.insert(anchor)
                && let Some(body) = self.note_bodies.get(&anchor).filter(|b| !b.is_empty())
            {
                found.push((anchor, marker, body.clone()));
            }
        }
        self.uncut_notes(found)
    }
}
