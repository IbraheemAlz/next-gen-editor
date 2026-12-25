//! Issue #722 — the footnotes of a section in columns stand in columns.
//!
//! Word sets them one after the other into the columns of their section,
//! filled evenly, whatever column their references are in: four notes of two
//! lines under two columns are two and two (measured; before Word 2013 a note
//! stayed under the column of its reference, which is not built). So the notes
//! of one page with the same columns are ONE text, set by the flow that sets a
//! balanced section ([`Paginator::least_columns`]), and all of them count when
//! one more is asked for. What comes out depends on the notes alone: the
//! fitter that reserves the room and the finished page agree.

use super::column_balance::ColumnText;
use super::*;

/// Issue #929 — the columns a section gives its footnotes itself, with the
/// scale and the direction of the section.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct NoteSpec {
    columns: ColumnSpec,
    scale: f32,
    rtl: bool,
}

/// The notes of one text, set.
pub(super) struct SetNotes {
    /// In the order of the text, hidden paragraphs included.
    pieces: Vec<Piece>,
    /// Down to the deepest line, and to the end of the space under it.
    text: f32,
    pub whole: f32,
}

/// A block of a note, or the part of it in one column.
struct Piece {
    note: usize,
    block: usize,
    column: usize,
    laid: LayoutBlock,
}

/// The notes at the end of the band being filled that are one text.
pub(super) struct ColumnNotes<'a> {
    columns: &'a ColumnLayout,
    /// The ones that stand there, and what the note in front of them leaves
    /// below itself.
    placed: Vec<&'a PendingNote>,
    above: f32,
    /// How high the text may be, with all that comes behind them.
    pub room: f32,
}

/// What became of notes that were to stand behind others.
#[derive(Default)]
pub(super) struct PlacedNotes {
    pub notes: Vec<PendingNote>,
    pub carry: Vec<NoteCarry>,
    /// The first one began although it had no room.
    pub clipped: bool,
}

/// What happens to a note that has no room for its first line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NoRoom {
    /// The line with its reference goes on to the next page, and with it all
    /// the notes of that line.
    Refuse,
    /// The note alone does, and every one behind it.
    Wait,
}

impl<'a> ColumnNotes<'a> {
    /// The notes at the end of `band`, `more` behind them, that stand in
    /// `columns`, in the room they take.
    pub(super) fn behind(
        band: &'a [PendingNote],
        columns: &'a ColumnLayout,
        more: &'a [PendingNote],
    ) -> Self {
        let other = |n: &PendingNote| n.columns != *columns;
        let others = band.iter().rposition(other);
        let (front, run) = band.split_at(others.map_or(0, |i| i + 1));
        let placed: Vec<&PendingNote> = run.iter().chain(more).collect();
        Self {
            columns,
            room: placed.iter().map(|n| n.height).sum(),
            above: band_space_below(front),
            placed,
        }
    }
}

impl PlacedNotes {
    pub(super) fn height(&self) -> f32 {
        self.notes.iter().map(|n| n.height).sum()
    }
}

impl<'r> Paginator<'r> {
    /// Issue #929 — the footnotes of the active section stand in `columns`
    /// (points, `scale` layout units each) whatever the columns of its text
    /// are. `None`: in those.
    pub fn set_footnote_columns(&mut self, columns: Option<ColumnSpec>, scale: f32, rtl: bool) {
        self.note_spec = columns.map(|columns| NoteSpec {
            columns,
            scale,
            rtl,
        });
    }

    /// The columns of the footnotes on a page of the section's own.
    pub(super) fn own_note_columns(&self) -> ColumnLayout {
        self.note_columns_over(self.content_width())
    }

    /// The same on the page being filled: in the text area of the section it
    /// begins with (issue #235).
    pub(super) fn note_columns(&self) -> ColumnLayout {
        if self.note_spec.is_none() && self.next_geometry.is_none() {
            return self.columns.clone();
        }
        self.note_columns_over(self.page_text_width())
    }

    fn note_columns_over(&self, text: f32) -> ColumnLayout {
        let (columns, scale, rtl) = match &self.note_spec {
            None => (&self.column_spec, self.column_scale, self.column_rtl),
            Some(s) => (&s.columns, s.scale, s.rtl),
        };
        ColumnLayout::resolve(columns, text, scale, rtl)
    }

    /// Whole notes of the active section.
    pub(super) fn uncut_notes(&self, notes: Vec<(NoteAnchor, String, NoteBody)>) -> Vec<NoteCarry> {
        let columns = self.own_note_columns();
        let uncut = |(anchor, marker, blocks)| NoteCarry {
            anchor,
            marker,
            blocks,
            first_block_index: 0,
            continued: false,
            columns: columns.clone(),
        };
        notes.into_iter().map(uncut).collect()
    }

    /// The notes at the end of the band, `more` behind them, that are one text
    /// with a note in `columns`, in the room they take.
    pub(super) fn column_notes<'a>(
        &'a self,
        columns: &'a ColumnLayout,
        more: &'a [PendingNote],
    ) -> ColumnNotes<'a> {
        ColumnNotes::behind(&self.cur_notes, columns, more)
    }

    /// Put `notes` into the band. The ones that wait for the next page are handed
    /// back.
    pub(super) fn commit_column_notes(&mut self, notes: PlacedNotes) -> Vec<NoteCarry> {
        if notes.clipped {
            let page = self.cur_page_index();
            self.watchdog.note(DegradeReason::FootnoteOverflow, page);
        }
        self.cur_notes.extend(notes.notes);
        notes.carry
    }

    /// The text area of the active section as one column.
    pub(super) fn text_column(&self) -> ColumnLayout {
        ColumnLayout::single(self.content_width()).shifted(self.section_shift())
    }

    /// Where notes of `columns` stand on the page being filled: with those of
    /// the active section when they are its own.
    pub(super) fn placed_columns(&self, columns: &ColumnLayout) -> ColumnLayout {
        if *columns == self.own_note_columns() {
            self.note_columns()
        } else {
            columns.clone()
        }
    }

    /// `notes` in `columns`, under a note that leaves `above` below itself.
    pub(super) fn set_notes(
        &self,
        columns: &ColumnLayout,
        notes: &[&[LayoutBlock]],
        above: f32,
    ) -> SetNotes {
        let shown = |blocks: &&[LayoutBlock]| blocks.iter().any(|b| !b.is_collapsed());
        let first = notes.iter().find(|n| shown(n)).copied().unwrap_or_default();
        let before = space_above(first);
        let lead = before - self.gap_rule.shared(above, before);
        /* A paragraph's id tells the flow, and here, whose parts are whose.
        Issue #857 — hidden paragraphs take no part in it. */
        let mut blocks = Vec::new();
        let mut owners: Vec<(u32, usize, usize)> = Vec::new();
        let mut next_id = 0_u32;
        let mut room = lead + 1.0;
        for (note, body) in notes.iter().enumerate() {
            for (block, laid) in body.iter().enumerate().filter(|(_, b)| !b.is_collapsed()) {
                let mut laid = laid.clone();
                owners.push((next_id, note, block));
                Self::for_each_paragraph_in_block(&mut laid, &mut |p| {
                    p.source_paragraph_id = next_id;
                    next_id += 1;
                });
                let (before, after) = stored_gaps(&laid);
                room += before + laid.size().height + after;
                blocks.push(laid);
            }
        }
        let text = ColumnText {
            columns: columns.clone(),
            blocks,
            lead,
            front: None,
            refit: false,
            refused: HashSet::new(),
            lower: false,
        };
        /* One under the other they have room for sure. */
        let mut set = self
            .least_columns(&text, room)
            .unwrap_or_else(|| self.fill_columns(&text, room));
        let below = column_balance::deepest_bottom(&set.blocks);
        for mut block in set.rest {
            let Point { x, y } = block.origin();
            block.set_origin(Point { x, y: y + below });
            set.blocks.push(block);
        }
        let mut owner = (0, 0);
        let mut placed = set
            .blocks
            .into_iter()
            .map(|mut laid| {
                let mut id = None;
                Self::for_each_paragraph_in_block(&mut laid, &mut |p| {
                    id = id.or(Some(p.source_paragraph_id));
                    p.source_paragraph_id = ParagraphBox::NO_SOURCE_ID;
                });
                if let Some(id) = id {
                    let after = owners.partition_point(|&(first, ..)| first <= id);
                    let (_, note, block) = owners[after - 1];
                    owner = (note, block);
                }
                Piece {
                    note: owner.0,
                    block: owner.1,
                    column: laid.column_in(columns),
                    laid,
                }
            })
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        let bottom = |b: &LayoutBlock| b.origin().y + b.size().height;
        let mut pieces = Vec::new();
        for (note, body) in notes.iter().enumerate() {
            let mut at = None;
            for (block, hidden) in body.iter().enumerate() {
                while let Some(p) = placed.next_if(|p| (p.note, p.block) == (note, block)) {
                    at = Some((p.column, bottom(&p.laid)));
                    pieces.push(p);
                }
                if hidden.is_collapsed() {
                    let next = placed.peek().map(|p| (p.column, p.laid.origin().y));
                    let (column, y) = at.or(next).unwrap_or_default();
                    let x = columns.column(column).x;
                    let mut laid = hidden.clone();
                    laid.set_origin(Point { x, y });
                    pieces.push(Piece {
                        note,
                        block,
                        column,
                        laid,
                    });
                }
            }
        }
        pieces.extend(placed);
        let shown = pieces.iter().map(|p| &p.laid).filter(|b| !b.is_collapsed());
        let (text, whole) = shown.fold((0.0_f32, 0.0_f32), |(text, whole), b| {
            (text.max(bottom(b)), whole.max(bottom(b) + stored_gaps(b).1))
        });
        SetNotes {
            pieces,
            text,
            whole,
        }
    }

    /// `fresh` notes behind those of `text`. The one that does not fit is cut
    /// where the columns are full and goes on on the next page, with every note
    /// behind it: nothing stands below a note that goes on. The first note of a
    /// page (`opens`) begins in any case.
    ///
    /// `None` when `no_room` refuses.
    pub(super) fn notes_in_columns(
        &self,
        text: &ColumnNotes,
        fresh: Vec<NoteCarry>,
        opens: bool,
        no_room: NoRoom,
    ) -> Option<PlacedNotes> {
        let ColumnNotes {
            columns,
            placed,
            above,
            room,
        } = text;
        let mut out = PlacedNotes::default();
        let last = placed.last().copied().or(self.cur_notes.last());
        if last.is_some_and(|n| n.continues_on_next) {
            out.carry = fresh;
            return Some(out);
        }
        let mut height: f32 = placed.iter().map(|n| n.height).sum();
        /* The room all of them take with `more` behind the others. */
        let with = |notes: &[PendingNote], more: &[LayoutBlock]| {
            let others = placed.iter().copied().chain(notes);
            let mut all: Vec<&[LayoutBlock]> = others.map(|n| &n.blocks[..]).collect();
            all.push(more);
            let set = self.set_notes(columns, &all, *above);
            let fits = set.text <= *room;
            (fits, set.whole.min(*room).max(set.text))
        };
        let mut fresh = fresh.into_iter();
        for c in fresh.by_ref() {
            /* Far too long to try. */
            let most = 2.0 * room * columns.count() as f32;
            let long = blocks_height(&c.blocks) > most;
            let whole = (!long).then(|| with(&out.notes, &c.blocks));
            if let Some((true, h)) = whole {
                out.notes.push(self.pending(c, h - height, false));
                height = height.max(h);
                continue;
            }
            let cut = self.cut_note(&c.blocks, most, |b| with(&out.notes, b));
            let (head, tail, first, h) = match cut {
                Some(cut) => cut,
                None if opens && out.notes.is_empty() => {
                    let (head, tail, first) = first_note_slice(&c.blocks, self.gap_rule);
                    out.clipped = true;
                    let (_, h) = with(&out.notes, &head);
                    (head, tail, first, h)
                }
                None if no_room == NoRoom::Wait => {
                    out.carry.push(c);
                    break;
                }
                None => return None,
            };
            let goes_on = !tail.is_empty();
            if goes_on {
                out.carry.push(NoteCarry {
                    anchor: c.anchor,
                    marker: c.marker.clone(),
                    blocks: tail,
                    first_block_index: c.first_block_index + first,
                    continued: true,
                    columns: c.columns.clone(),
                });
            }
            let head = NoteCarry { blocks: head, ..c };
            out.notes.push(self.pending(head, h - height, goes_on));
            break;
        }
        out.carry.extend(fresh);
        Some(out)
    }

    /// The note `c` on the page being filled.
    pub(super) fn pending(&self, c: NoteCarry, height: f32, goes_on: bool) -> PendingNote {
        PendingNote {
            anchor: c.anchor,
            marker: c.marker,
            blocks: c.blocks,
            height: height.max(0.0),
            first_block_index: c.first_block_index,
            continued_from_previous: c.continued,
            continues_on_next: goes_on,
            columns: self.placed_columns(&c.columns),
        }
    }

    /// `blocks` cut behind the last line, or row, up to which they have room
    /// (`with`), the notice that they go on included: `(head, tail, index of
    /// the block the tail opens with, room taken)`.
    ///
    /// Lines more than `most` below the start of the note never have room.
    /// Issue #1442 — they are neither tried nor copied before the cut is
    /// found: a note of 10,000 lines had each of them set thousands of times.
    fn cut_note(
        &self,
        blocks: &[LayoutBlock],
        most: f32,
        with: impl Fn(&[LayoutBlock]) -> (bool, f32),
    ) -> Option<(Vec<LayoutBlock>, Vec<LayoutBlock>, u32, f32)> {
        let mut ends: Vec<f32> = Vec::new();
        for b in blocks.iter().filter(|b| !b.is_collapsed()) {
            let top = b.origin().y;
            match b {
                LayoutBlock::Paragraph(p) => {
                    ends.extend(p.lines.iter().map(|l| top + l.origin.y + l.height));
                }
                LayoutBlock::Table(t) => {
                    ends.extend(t.rows.iter().map(|r| top + r.origin.y + r.size.height));
                }
            }
        }
        let near = &blocks[..blocks.partition_point(|b| b.origin().y <= most)];
        let is_part = near.len() < blocks.len();
        /* The first line is tried in any case. */
        let last = ends.partition_point(|end| *end <= most).max(1);
        let mut found = None;
        let (mut from, mut to) = (0, last.min(ends.len()));
        while from < to {
            let at = from + (to - from) / 2;
            let depth = ends[at] + BALANCE_ROOM_EPSILON;
            let (mut head, tail, _) = split_note_blocks(near, depth, self.gap_rule);
            if head.is_empty() {
                from = at + 1;
                continue;
            }
            if let Some(notice) = self.notice().filter(|_| is_part || !tail.is_empty()) {
                append_stacked(&mut head, notice);
            }
            let (fits, height) = with(&head);
            if fits {
                found = Some((depth, head, height));
                from = at + 1;
            } else {
                to = at;
            }
        }
        let (depth, head, height) = found?;
        let (_, tail, first) = split_note_blocks(blocks, depth, self.gap_rule);
        Some((head, tail, first, height))
    }

    /// How high the band gets with `more` whole at its end, down to its last
    /// line (issue #1056). Behind a note that goes on they wait and take
    /// nothing. `None`: they are far too long.
    pub(super) fn band_with(&self, more: &[NoteCarry]) -> Option<f32> {
        let last = self.cur_notes.last();
        if more.is_empty() || last.is_some_and(|n| n.continues_on_next) {
            return Some(self.cur_footnote_height);
        }
        let columns = self.note_columns();
        let text = self.column_notes(&columns, &[]);
        let columns = text.columns.count() as f32;
        let one_column: f32 = more.iter().map(|n| blocks_height(&n.blocks)).sum();
        if one_column > 2.0 * self.geometry.content_height() * columns {
            return None;
        }
        let placed = text.placed.iter().map(|n| &n.blocks[..]);
        let more = more.iter().map(|n| &n.blocks[..]);
        let all: Vec<&[LayoutBlock]> = placed.chain(more).collect();
        let set = self.set_notes(text.columns, &all, text.above);
        Some(self.cur_footnote_height - text.room + self.gap_to_open() + set.text)
    }

    /// `notes` at the end of the band, all of which may be `room` high (issue
    /// #1056).
    pub(super) fn notes_below(&self, room: f32, notes: Vec<NoteCarry>) -> Option<PlacedNotes> {
        let columns = self.note_columns();
        let mut text = self.column_notes(&columns, &[]);
        let left = room - self.cur_footnote_height - self.gap_to_open();
        text.room += (left + BALANCE_ROOM_EPSILON).max(0.0);
        self.notes_in_columns(&text, notes, false, NoRoom::Refuse)
    }

    /// The room of the separator when the next note is the first of the band.
    fn gap_to_open(&self) -> f32 {
        if self.band_is_open() {
            0.0
        } else {
            self.footnote_gap(false)
        }
    }

    /// The room the notes in columns take, anew: some of them left the page.
    pub(super) fn measure_column_notes(&mut self) {
        let mut from = 0;
        while from < self.cur_notes.len() {
            let to = from + run_length(&self.cur_notes[from..]);
            let (front, run) = self.cur_notes[..to].split_at(from);
            if run[0].columns.is_multi() {
                let all: Vec<&[LayoutBlock]> = run.iter().map(|n| &n.blocks[..]).collect();
                let set = self.set_notes(&run[0].columns, &all, band_space_below(front));
                let mut height = set.whole;
                for note in &mut self.cur_notes[from..to] {
                    note.height = std::mem::take(&mut height);
                }
            }
            from = to;
        }
    }

    /// The entries of a finished band, and the columns of those that stand in
    /// columns.
    pub(super) fn set_band(
        &self,
        notes: Vec<PendingNote>,
    ) -> (Vec<FootnoteEntry>, Vec<ColumnRegion>) {
        let mut entries = Vec::with_capacity(notes.len());
        let mut regions = Vec::new();
        let (mut bottom, mut above) = (0.0_f32, 0.0_f32);
        let mut notes = notes.into_iter().peekable();
        while let Some(n) = notes.next() {
            if !n.columns.is_multi() {
                let y = bottom - NoteRoom::new(above, &n.blocks, self.gap_rule).lift;
                above = n.space_below();
                bottom += n.height;
                let area = n.columns.column(0);
                entries.push(FootnoteEntry {
                    id: n.anchor.id,
                    kind: n.anchor.kind,
                    marker: n.marker,
                    origin: Point { x: area.x, y },
                    width: area.width,
                    blocks: n.blocks,
                    first_block_index: n.first_block_index,
                    continued_from_previous: n.continued_from_previous,
                    continues_on_next: n.continues_on_next,
                });
                continue;
            }
            let mut run = vec![n];
            while let Some(n) = notes.next_if(|n| n.columns == run[0].columns) {
                run.push(n);
            }
            regions.push(self.set_run(&run, above, bottom, &mut entries));
            above = 0.0;
            bottom += run.iter().map(|n| n.height).sum::<f32>();
        }
        (entries, regions)
    }

    /// One entry per note and column of a `run` that begins at `top`.
    fn set_run(
        &self,
        run: &[PendingNote],
        above: f32,
        top: f32,
        entries: &mut Vec<FootnoteEntry>,
    ) -> ColumnRegion {
        let columns = &run[0].columns;
        let first_block = entries.len();
        let blocks: Vec<&[LayoutBlock]> = run.iter().map(|n| &n.blocks[..]).collect();
        let set = self.set_notes(columns, &blocks, above);
        let last_column = set.pieces.iter().map(|p| p.column).max().unwrap_or(0);
        let mut at = None;
        for piece in set.pieces {
            let n = &run[piece.note];
            let area = columns.column(piece.column);
            let Point { x, y } = piece.laid.origin();
            if at != Some((piece.note, piece.column)) {
                let begins = at.is_none_or(|(note, _)| note != piece.note);
                at = Some((piece.note, piece.column));
                if let Some(above) = entries.last_mut().filter(|_| !begins) {
                    above.continues_on_next = false;
                }
                entries.push(FootnoteEntry {
                    id: n.anchor.id,
                    kind: n.anchor.kind,
                    marker: n.marker.clone(),
                    origin: Point {
                        x: area.x,
                        y: top + y,
                    },
                    width: area.width,
                    blocks: Vec::new(),
                    first_block_index: n.first_block_index + piece.block as u32,
                    continued_from_previous: !begins || n.continued_from_previous,
                    continues_on_next: false,
                });
            }
            let Some(entry) = entries.last_mut() else {
                continue;
            };
            entry.continues_on_next = n.continues_on_next && piece.block + 1 == n.blocks.len();
            let mut laid = piece.laid;
            laid.set_origin(Point {
                x: x - area.x,
                y: top + y - entry.origin.y,
            });
            entry.blocks.push(laid);
        }
        ColumnRegion {
            first_block,
            layout: columns.clone(),
            last_column,
            top,
            bottom: top + set.text,
        }
    }
}

/// How many of `notes` from the first on are one text.
fn run_length(notes: &[PendingNote]) -> usize {
    let with_first = |n: &&PendingNote| n.columns == notes[0].columns;
    notes.iter().take_while(with_first).count()
}
