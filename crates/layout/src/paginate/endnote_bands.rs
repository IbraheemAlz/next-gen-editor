//! Issue #80 — endnotes stand below the last line of their section or of the
//! document.
//!
//! Sections that share a page (issue #1003) each have theirs there, with text
//! in between: a band begins, under a separator of its own, wherever text
//! stands above the next note (issue #1183). The finished page holds them as
//! one [`NoteBand`], measured from the first.

use super::column_balance::deepest_bottom;
use super::note_columns::{ColumnNotes, NoRoom};
use super::*;

/// Endnotes that follow one another without text in between.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EndnoteBand {
    /// Where the first one begins, below the top of the text area.
    pub top: f32,
    /// How many blocks of text the page had by then.
    blocks_above: usize,
    notes: Vec<PendingNote>,
}

impl Paginator<'_> {
    /// Issue #80 — append note stories as a TRAILING band beneath the
    /// body (endnotes at section / document end). Entries stack in the
    /// given order below the current cursor with the separator gap; a
    /// note that does not fit splits at a line boundary and continues
    /// at the top of the next page (the continuation separator paints
    /// full-width).
    ///
    /// Issue #1183 — the section's text ends above them, so its columns are
    /// evened out first (measured in Word, whatever break follows). Issue #929
    /// — they stand in those columns, laid out for the narrowest of them.
    pub fn push_trailing_notes(&mut self, notes: Vec<(NoteAnchor, String, NoteBody)>) {
        let mut queue: VecDeque<NoteCarry> = notes
            .into_iter()
            .filter(|(_, _, b)| !b.is_empty())
            .map(|(anchor, marker, blocks)| NoteCarry {
                anchor,
                marker,
                blocks,
                first_block_index: 0,
                continued: false,
                columns: ColumnLayout::default(),
            })
            .collect();
        if queue.is_empty() {
            return;
        }
        self.leave_columns();
        if self.columns.is_multi() {
            return self.push_notes_in_columns(queue.into());
        }
        let notice_h = self.notice().map_or(0.0, blocks_height);
        while let Some(c) = queue.pop_front() {
            /* Issue #278 — a page the endnotes open still shows its
            header / footer notes (a no-op once seeded). */
            self.seed_band_notes();
            let open = self.ends_in_endnotes().then(|| self.cur_endnotes.last());
            let above = open.flatten().map(|b| band_space_below(&b.notes));
            let sep = match above {
                Some(_) => 0.0,
                None => {
                    self.note_separator(engine::NoteKind::Endnote, c.continued)
                        .height
                }
            };
            let remaining = self.body_budget() - sep;
            let room = NoteRoom::new(above.unwrap_or(0.0), &c.blocks, self.gap_rule);
            let fits = if self.capped {
                Some(room.whole)
            } else {
                room.within(0.0, remaining)
            };
            if let Some(h) = fits {
                self.place_endnote(c, h, sep, false);
                continue;
            }
            let split_budget = remaining - notice_h + room.lift;
            let (mut head, mut tail, mut tail_first) = if split_budget > 0.0 {
                split_note_blocks(&c.blocks, split_budget, self.gap_rule)
            } else {
                (Vec::new(), c.blocks.clone(), 0)
            };
            if head.is_empty() {
                let fresh = self.page_is_empty() && !self.band_is_open();
                if !fresh {
                    /* Nothing of it fits here: close the page and retry on
                    a fresh one (the fresh page always makes progress), below
                    the text that had no room either (issue #1056). */
                    queue.push_front(c);
                    self.flush_page();
                    self.flow(Vec::new());
                    self.leave_columns();
                    continue;
                }
                let (h0, t0, f0) = first_note_slice(&c.blocks, self.gap_rule);
                head = h0;
                tail = t0;
                tail_first = f0;
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let continues = !tail.is_empty();
            if continues {
                if let Some(notice) = self.notice() {
                    append_stacked(&mut head, notice);
                }
                queue.push_front(NoteCarry {
                    anchor: c.anchor,
                    marker: c.marker.clone(),
                    blocks: tail,
                    first_block_index: c.first_block_index + tail_first,
                    continued: true,
                    columns: ColumnLayout::default(),
                });
            }
            let hh = room.slice(&head, self.gap_rule);
            let cut = NoteCarry {
                anchor: c.anchor,
                marker: c.marker,
                blocks: head,
                first_block_index: c.first_block_index,
                continued: c.continued,
                columns: c.columns,
            };
            self.place_endnote(cut, hh, sep, continues);
            if continues {
                self.flush_page();
            }
        }
    }

    /// What comes next stands below the text of the active section, which ends
    /// here, and below a letter that reaches further down (issue #983).
    fn leave_columns(&mut self) {
        self.even_out_columns();
        self.cur_column_index = 0;
        self.go_below_letters();
    }

    /// Issue #929 — endnotes behind text in columns are one text in the same
    /// columns, filled evenly (measured in Word). The ones a page has no room
    /// for fill the next.
    ///
    /// Ends: a page that is empty takes at least one line of them, one that is
    /// not is followed by an empty one.
    fn push_notes_in_columns(&mut self, mut notes: Vec<NoteCarry>) {
        while let Some(first) = notes.first() {
            let continued = first.continued;
            self.seed_band_notes();
            let columns = self.columns.clone();
            for note in &mut notes {
                note.columns = columns.clone();
            }
            let open = self.ends_in_endnotes();
            let sep = match open {
                true => 0.0,
                false => {
                    let kind = engine::NoteKind::Endnote;
                    self.note_separator(kind, continued).height
                }
            };
            let room = match self.capped {
                true => f32::INFINITY,
                false => self.body_budget() - sep,
            };
            let fresh = self.page_is_empty() && !self.band_is_open();
            let band = self.cur_endnotes.last().filter(|_| open);
            let band = band.map_or(&[][..], |b| &b.notes);
            let mut text = ColumnNotes::behind(band, &columns, &[]);
            text.room += room.max(0.0);
            let set = self.notes_in_columns(&text, notes, fresh, NoRoom::Wait);
            let set = set.unwrap_or_default();
            if set.clipped {
                let page = self.cur_page_index();
                self.watchdog.note(DegradeReason::FootnoteOverflow, page);
            }
            let height = set.height();
            if !set.notes.is_empty() {
                let band = self.endnote_band(sep);
                band.notes.extend(set.notes);
                self.advance_past(height, 0.0);
            }
            notes = set.carry;
            if !notes.is_empty() {
                self.flush_page();
            }
        }
    }

    /// The band the next endnote of the page stands in; a new one opens `sep`
    /// below the cursor.
    fn endnote_band(&mut self, sep: f32) -> &mut EndnoteBand {
        if !self.ends_in_endnotes() {
            self.cur_y += sep;
            self.cur_endnotes.push(EndnoteBand {
                top: self.cur_y,
                blocks_above: self.cur_blocks.len(),
                notes: Vec::new(),
            });
        }
        let last = self.cur_endnotes.len() - 1;
        &mut self.cur_endnotes[last]
    }

    /// The last thing on the page being filled is an endnote: the next one
    /// goes on in its band.
    pub(super) fn ends_in_endnotes(&self) -> bool {
        let last = self.cur_endnotes.last();
        last.is_some_and(|band| band.blocks_above == self.cur_blocks.len())
    }

    /// Issue #80 — stack one endnote entry (or slice) onto the current
    /// page's trailing band and advance the cursor past it.
    fn place_endnote(&mut self, c: NoteCarry, height: f32, sep: f32, continues: bool) {
        let note = PendingNote {
            anchor: c.anchor,
            marker: c.marker,
            blocks: c.blocks,
            height,
            first_block_index: c.first_block_index,
            continued_from_previous: c.continued,
            continues_on_next: continues,
            columns: self.text_column(),
        };
        self.endnote_band(sep).notes.push(note);
        self.advance_past(height, 0.0);
    }

    /// The endnotes of the page being left.
    pub(super) fn turn_endnotes(&mut self) -> NoteBand {
        let bands = std::mem::take(&mut self.cur_endnotes);
        let first = bands.first();
        let continuation = first
            .and_then(|b| b.notes.first())
            .is_some_and(|n| n.continued_from_previous);
        let separator = |goes_on| self.note_separator(engine::NoteKind::Endnote, goes_on);
        let top = first.map_or(0.0, |b| b.top);
        let mut all = NoteBand {
            y: first.map_or(0.0, |b| self.geometry.margins.top + b.top),
            continuation,
            separator: separator(continuation),
            ..Default::default()
        };
        for band in bands {
            let down = band.top - top;
            let before = all.entries.len();
            if before > 0 {
                all.reopened.push((before, separator(false)));
            }
            let (entries, columns) = self.set_band(band.notes);
            all.entries.extend(entries.into_iter().map(|mut e| {
                e.origin.y += down;
                e
            }));
            all.columns.extend(columns.into_iter().map(|mut c| {
                c.first_block += before;
                c.top += down;
                c.bottom += down;
                c
            }));
        }
        all
    }
}

/// Where the text of the last of `notes` ends, from the page's top edge.
pub(super) fn last_line(notes: &NoteBand) -> f32 {
    let ends = notes
        .entries
        .iter()
        .map(|e| notes.y + e.origin.y + deepest_bottom(&e.blocks));
    ends.fold(0.0, f32::max)
}
