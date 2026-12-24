//! Issues #278 / #319 — the footnotes of a page's header and footer, and the
//! ones the page before left over.
//!
//! A page is read from its header through its text to its footer, and its notes
//! stand in that order. The header's open the band before any line of the text
//! is fitted. The footer's stand behind those of the text, which are known when
//! the page is full: until then room for them is kept free at its foot, as much
//! as they can need, and they are placed as the page is turned.
//!
//! One note stands in one place. A header repeats on every page, its note
//! stands on the first page that shows it, and a note that several places refer
//! to ([`Paginator::with_notes_once`]) stands with the first of them.
//!
//! The notes of a header or a footer take at most
//! `1 - NOTE_BODY_RESERVE_FRACTION` of what is left of a page; the first that
//! does not fit is cut, every one behind it waits, and both open the band of the
//! next page, where the first of them always begins. There they have all the
//! room, and no text comes before the page they end on (issue #1079,
//! `Paginator::turn_page`).

use super::*;
use std::collections::HashSet;

impl<'r> Paginator<'r> {
    /// Issue #319 — the notes more than one place refers to.
    pub fn with_notes_once(mut self, notes: Arc<HashSet<NoteAnchor>>) -> Self {
        self.note_once = notes;
        self
    }

    /// Issue #278 — footnotes an earlier paginator's pages already carry: who
    /// asks for one of them again does not place it again.
    pub fn with_placed_band_notes(mut self, placed: impl IntoIterator<Item = NoteAnchor>) -> Self {
        self.band_notes_placed.extend(placed);
        self
    }

    /// Whether `note` has its place already: on a page, or waiting for the
    /// next one.
    pub(super) fn has_note(&self, note: NoteAnchor) -> bool {
        self.cur_notes.iter().any(|n| n.anchor == note)
            || self.footnote_carry.iter().any(|c| c.anchor == note)
            || self.band_notes_placed.contains(&note)
    }

    /// Whether the band has its separator, or the room for one.
    pub(super) fn band_is_open(&self) -> bool {
        !self.cur_notes.is_empty() || self.footer_room > 0.0
    }

    /// The footnotes `band` refers to that have no place yet.
    fn notes_of_band(&self, band: Option<&HeaderFooterBox>) -> Vec<NoteCarry> {
        let mut fresh: Vec<(NoteAnchor, String, NoteBody)> = Vec::new();
        for (note, marker) in band.map(collect_band_anchors).unwrap_or_default() {
            let known = self.has_note(note) || fresh.iter().any(|(a, ..)| *a == note);
            if known || !is_page_band_note(note) {
                continue;
            }
            if let Some(body) = self.note_bodies.get(&note).filter(|b| !b.is_empty()) {
                fresh.push((note, marker, body.clone()));
            }
        }
        self.uncut_notes(fresh)
    }

    /// How much of what is left of the page the notes of its header and footer
    /// may take.
    fn band_room(&self) -> f32 {
        self.note_room(1.0 - NOTE_BODY_RESERVE_FRACTION, false)
    }

    /// The room for more notes in `share` of what is left of the page; the
    /// first of them is `continued` from the page before. Past the page cap,
    /// all there is.
    fn note_room(&self, share: f32, continued: bool) -> f32 {
        if self.capped {
            return f32::INFINITY;
        }
        let separator = if self.band_is_open() {
            0.0
        } else {
            self.footnote_gap(continued)
        };
        (self.body_budget().max(0.0) * share - separator).max(0.0)
    }

    /// The notes of the page's header, and room for its footer's: once per
    /// page, before anything is fitted on it.
    pub(super) fn seed_band_notes(&mut self) {
        if std::mem::replace(&mut self.band_notes_seeded, true) {
            return;
        }
        let header = self.notes_of_band(self.headers.resolve(self.page_role()));
        if !header.is_empty() {
            self.band_notes_placed
                .extend(header.iter().map(|n| n.anchor));
            if self.footnote_carry.is_empty() {
                self.footnote_carry = self.extend_band(header, self.band_room(), true);
                self.recompute_footnote_height();
            } else {
                self.footnote_carry.extend(header);
            }
        }
        self.keep_footer_room();
    }

    /// The notes of the page's footer that have no place yet, and the most
    /// room they can need below those of the text.
    pub(super) fn keep_footer_room(&mut self) {
        let waiting = self.notes_of_band(self.footers.resolve(self.page_role()));
        let same = |(a, b): (&NoteCarry, &NoteCarry)| a.anchor == b.anchor;
        if waiting.len() == self.footer_notes.len()
            && waiting.iter().zip(&self.footer_notes).all(same)
        {
            return;
        }
        self.footer_notes = waiting;
        self.footer_room = 0.0;
        self.recompute_footnote_height();
        /* A note of the page goes on on the next one: they wait too. */
        if self.footnote_carry.is_empty() && !self.footer_notes.is_empty() {
            let notes: Vec<&[LayoutBlock]> =
                self.footer_notes.iter().map(|n| &n.blocks[..]).collect();
            let columns = self.note_columns();
            let need = if columns.is_multi() {
                self.set_notes(&columns, &notes, 0.0).whole
            } else {
                notes.iter().map(|blocks| stacked_height(blocks)).sum()
            };
            self.footer_room = self.band_room().min(need);
            self.recompute_footnote_height();
        }
    }

    /// The same once notes have left the page or stand on it anew: the footer's
    /// may no longer wait behind one that goes on.
    pub(super) fn keep_footer_room_again(&mut self) {
        if self.footer_room == 0.0 {
            self.footer_notes.clear();
        }
        self.keep_footer_room();
    }

    /// The page is full: the notes of its footer take the room kept for them.
    pub(super) fn place_footer_notes(&mut self) {
        let room = std::mem::take(&mut self.footer_room);
        let mut notes = std::mem::take(&mut self.footer_notes);
        if notes.is_empty() {
            return;
        }
        self.band_notes_placed
            .extend(notes.iter().map(|n| n.anchor));
        if self.footnote_carry.is_empty() {
            notes = self.extend_band(notes, room, false);
        }
        self.footnote_carry.extend(notes);
        self.recompute_footnote_height();
    }

    /// Issue #80 — open the band of a fresh page with what the page before left
    /// over. Issue #1079 — it has the whole page: text comes only behind it.
    pub(super) fn apply_footnote_carry(&mut self) {
        let carry = std::mem::take(&mut self.footnote_carry);
        if let Some(first) = carry.first() {
            let room = self.note_room(1.0, first.continued);
            self.footnote_carry = self.extend_band(carry, room, true);
            self.recompute_footnote_height();
        }
    }

    /// The notes that open the page being filled have their room anew: it is
    /// another section's now, of another size perhaps.
    pub(super) fn refit_carried_notes(&mut self) {
        let notes = std::mem::take(&mut self.cur_notes);
        if notes.is_empty() {
            return;
        }
        let carried = notes.into_iter().map(|n| NoteCarry {
            anchor: n.anchor,
            marker: n.marker,
            blocks: n.blocks,
            first_block_index: n.first_block_index,
            continued: n.continued_from_previous,
            columns: n.columns,
        });
        let waiting = std::mem::take(&mut self.footnote_carry);
        self.footnote_carry = carried.chain(waiting).collect();
        self.recompute_footnote_height();
        self.apply_footnote_carry();
        self.pass_pages_of_notes(false);
    }

    /// `notes` behind those of the page, in `room` for them. The one that does
    /// not fit is cut, and handed back with every one behind it, for the next
    /// page. One that cannot even begin waits as a whole, unless nothing is in
    /// front of it and it must `begin` here: then its first line is clipped
    /// (`FootnoteOverflow`).
    fn extend_band(&mut self, notes: Vec<NoteCarry>, room: f32, begin: bool) -> Vec<NoteCarry> {
        let notice_h = self.notice().map_or(0.0, blocks_height);
        let mut used = 0.0_f32;
        let mut rest: Vec<NoteCarry> = Vec::new();
        let mut full = false;
        let mut notes = notes.into_iter().peekable();
        while let Some(c) = notes.next() {
            if full {
                rest.push(c);
                continue;
            }
            let opens = begin && self.cur_notes.is_empty();
            let columns = self.placed_columns(&c.columns);
            if columns.is_multi() {
                let mut run = vec![c];
                while let Some(c) = notes.next_if(|c| c.columns == run[0].columns) {
                    run.push(c);
                }
                let mut text = self.column_notes(&columns, &[]);
                text.room += room - used;
                let placed = self.notes_in_columns(&text, run, opens, NoRoom::Wait);
                let placed = placed.unwrap_or_default();
                used += placed.height();
                rest = self.commit_column_notes(placed);
                full = !rest.is_empty();
                continue;
            }
            let fit = NoteRoom::new(band_space_below(&self.cur_notes), &c.blocks, self.gap_rule);
            if let Some(height) = fit.within(used, room) {
                used += height;
                self.cur_notes.push(self.pending(c, height, false));
                continue;
            }
            full = true;
            let budget = room - used - notice_h + fit.lift;
            let (mut head, mut tail, mut tail_first) = if budget > 0.0 {
                split_note_blocks(&c.blocks, budget, self.gap_rule)
            } else {
                (Vec::new(), c.blocks.clone(), 0)
            };
            if head.is_empty() {
                if !opens {
                    rest.push(c);
                    continue;
                }
                (head, tail, tail_first) = first_note_slice(&c.blocks, self.gap_rule);
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let goes_on = !tail.is_empty();
            if goes_on {
                if let Some(notice) = self.notice() {
                    append_stacked(&mut head, notice);
                }
                rest.push(NoteCarry {
                    anchor: c.anchor,
                    marker: c.marker.clone(),
                    blocks: tail,
                    first_block_index: c.first_block_index + tail_first,
                    continued: true,
                    columns: c.columns.clone(),
                });
            }
            let height = fit.slice(&head, self.gap_rule);
            used += height;
            let head = NoteCarry { blocks: head, ..c };
            self.cur_notes.push(self.pending(head, height, goes_on));
        }
        rest
    }

    /// Issue #319 — the page takes these notes, and those that wait behind
    /// them: nobody places them a second time.
    pub(super) fn note_placed(&mut self, notes: &[PendingNote], carry: &[NoteCarry]) {
        let notes = notes.iter().map(|n| n.anchor);
        let placed = notes.chain(carry.iter().map(|c| c.anchor));
        let once = placed.filter(|a| self.note_once.contains(a));
        self.band_notes_placed.extend(once);
    }

    /// Issue #80 / #87 — un-commit the notes a relocated keep-chain
    /// carried: the anchors leave this page's band (they re-commit on
    /// the page the chain lands on, from the chain's own glyphs) and
    /// any carry they produced is dropped — the full body re-collects.
    pub(super) fn uncommit_notes(&mut self, anchors: &[NoteAnchor]) {
        let own = anchors.iter().copied().collect();
        if self.take_notes_off(&own, self.cur_blocks.len()) {
            self.keep_footer_room_again();
        }
    }

    /// Take the notes off the page that go with text of which `own` are the
    /// references. The first `left` blocks of the page are what stays. `false`
    /// when none of them goes.
    pub(super) fn take_notes_off(&mut self, own: &HashSet<NoteAnchor>, left: usize) -> bool {
        let gone = own.iter().filter(|n| self.goes_with_the_text(**n, left));
        let gone: HashSet<NoteAnchor> = gone.copied().collect();
        if gone.is_empty() {
            return false;
        }
        self.cur_notes.retain(|n| !gone.contains(&n.anchor));
        self.footnote_carry.retain(|c| !gone.contains(&c.anchor));
        self.band_notes_placed.retain(|a| !gone.contains(a));
        self.measure_column_notes();
        self.recompute_footnote_height();
        true
    }

    /// Whether `note` leaves the page with text of which the first `left`
    /// blocks are no part. One that several places refer to stays with a
    /// reference that is still here, and where it came from the page before.
    fn goes_with_the_text(&self, note: NoteAnchor, left: usize) -> bool {
        if !self.note_once.contains(&note) {
            return true;
        }
        let begun = self.cur_notes.iter();
        let mut begun = begun.filter(|n| !n.continued_from_previous);
        let mut waits = self.footnote_carry.iter().filter(|c| !c.continued);
        let header = self.headers.resolve(self.page_role());
        let mut here = header.map(collect_band_anchors).unwrap_or_default();
        here.extend(
            self.cur_blocks[..left]
                .iter()
                .flat_map(collect_note_anchors),
        );
        (begun.any(|n| n.anchor == note) || waits.any(|c| c.anchor == note))
            && !here.iter().any(|(a, _)| *a == note)
    }

    pub(super) fn recompute_footnote_height(&mut self) {
        self.cur_footnote_height = if self.band_is_open() {
            let first = self.cur_notes.first();
            self.footnote_gap(first.is_some_and(|n| n.continued_from_previous))
                + self.cur_notes.iter().map(|n| n.height).sum::<f32>()
                + self.footer_room
        } else {
            0.0
        };
    }
}
